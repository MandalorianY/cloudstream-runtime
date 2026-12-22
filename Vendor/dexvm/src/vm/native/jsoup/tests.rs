//! Unit tests for the org.jsoup host shims — these are in `JSOUP_TABLE`,
//! exercised with a real dom_query document.

use super::*;
use crate::vm::native::test_support::{bool_of, int_of, s, s_of};

/// A bare document value (like `Jsoup.parse(html)`, minus the Response seam).
fn doc_of(vm: &mut Vm, html: &str, base: Option<&str>) -> JValue {
    let mut d = JsoupDocRef::new(Document::from(html));
    d.base = base.map(|x| x.to_string());
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(d)).unwrap()
}

/// Decode an already-evaluated string result (no borrow overlap).
fn jstr_of(vm: &mut Vm, v: JValue) -> String {
    jstr(vm, v).unwrap()
}

/// Decode a List payload into its string elements. Macro: the native call
/// runs first, then `vm` is reborrowed for decoding.
macro_rules! list_of {
    ($vm:expr, $call:expr) => {{
        let r = $call.unwrap();
        let items: Vec<JValue> = match payload($vm, r) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        items
            .into_iter()
            .map(|v| jstr($vm, v).unwrap())
            .collect::<Vec<String>>()
    }};
}

#[test]
fn entity_names_match_android_jsoup_in_text_and_attributes() {
    // org.jsoup:jsoup 1.22.1, the Android host's pinned version.
    for (input, text, attribute) in [
        ("&amp;&lt;&gt;&quot;", "&<>\"", "&<>\""),
        (
            "&exist; &exists; &acE;",
            "∃ &exists; ∾\u{333}",
            "∃ &exists; ∾\u{333}",
        ),
        ("&copy &trade &copyé", "© &trade ©é", "© &trade ©é"),
        (
            "&copyx &copy= &copy- &copy_",
            "©x ©= ©- ©_",
            "&copyx &copy= &copy- &copy_",
        ),
        (
            "&notin; &notin &amp;copy;",
            "∉ ¬in &copy;",
            "∉ &notin &copy;",
        ),
        ("&CounterClockwiseContourIntegral;", "∳", "∳"),
    ] {
        assert_eq!(unescape_entities(input, false), text);
        assert_eq!(unescape_entities(input, true), attribute);
    }
}

#[test]
fn numeric_entities_consume_only_their_digits() {
    for mode in [false, true] {
        assert_eq!(
            unescape_entities("&#65abc &#x41; &#X1F600 &#0;", mode),
            "Aabc A 😀 \0"
        );
        assert_eq!(
            unescape_entities("&#128; &#129; &#x110000; &#99999999999;", mode),
            "€ \u{81} � �"
        );
        // Preserve invalid syntax and lone surrogates that the UTF-8 VM cannot represent.
        assert_eq!(
            unescape_entities("&#-1; &#x; &#xD800;", mode),
            "&#-1; &#x; &#xD800;"
        );
    }
}

#[test]
fn normalize_attr_values_handles_multibyte_before_bracket() {
    // Regression: the fragment was sliced with char indexes as byte
    // offsets, panicking with "not a char boundary" on multibyte selectors
    // (e.g. moetruyen search CSS).
    let quoted = normalize_attr_values("a[href*=/truyện/]");
    assert_eq!(quoted, "a[href*=\"/truyện/\"]");

    let quoted_tail = normalize_attr_values("div.mới[data-x=y]");
    assert_eq!(quoted_tail, "div.mới[data-x=\"y\"]");

    let untouched = normalize_attr_values("p.title");
    assert_eq!(untouched, "p.title");

    let already_quoted = normalize_attr_values("a[href*=\"/truyện/\"]");
    assert_eq!(already_quoted, "a[href*=\"/truyện/\"]");
}

#[test]
fn select_size_first_document_text() {
    with_vm(|vm| {
        let html = "<div id=\"a\"><p class=\"ch\">Chap 1</p></div>\
                    <div id=\"b\"><p class=\"ch\">Chap 2</p></div>";
        let doc = doc_of(vm, html, None);
        let sel_div = s(vm, "div");
        let divs = document_select(vm, &[doc, sel_div]).unwrap();
        assert_eq!(int_of(elements_size(vm, &[divs]).unwrap()), 2);
        assert!(!bool_of(elements_is_empty(vm, &[divs]).unwrap()));

        let sel_ch = s(vm, "p.ch");
        let chs = elements_select(vm, &[divs, sel_ch]).unwrap();
        assert_eq!(int_of(elements_size(vm, &[chs]).unwrap()), 2);

        let t = document_text(vm, &[doc]).unwrap();
        assert_eq!(jstr_of(vm, t), "Chap 1 Chap 2");

        // first() picks the first match; id_attr reflects the "id" attribute.
        let first = elements_first(vm, &[chs]).unwrap();
        let id = element_id_attr(vm, &[first]).unwrap();
        assert_eq!(jstr_of(vm, id), "");
        let parent = element_parent(vm, &[first]).unwrap();
        let sel_id = s(vm, "id");
        let pid = element_attr(vm, &[parent, sel_id]).unwrap();
        assert_eq!(jstr_of(vm, pid), "a");
    });
}

#[test]
fn document_get_element_by_id_returns_matching_element() {
    with_vm(|vm| {
        let doc = doc_of(vm, "<div id='chapter'><span>one</span></div>", None);
        let id = s(vm, "chapter");
        let element = document_get_element_by_id(vm, &[doc, id]).unwrap();
        assert!(!element.is_null());
        assert_eq!(s_of!(vm, element_tag_name(vm, &[element])), "div");
        let missing_id = s(vm, "missing");
        let missing = document_get_element_by_id(vm, &[doc, missing_id]).unwrap();
        assert!(missing.is_null());
    });
}

#[test]
fn element_data_and_value_follow_jsoup_conventions() {
    with_vm(|vm| {
        let doc = doc_of(
            vm,
            "<script>window.answer = 42;</script><input value='yes'><textarea>hello</textarea>",
            None,
        );
        let selector = s(vm, "script");
        let selected = document_select(vm, &[doc, selector]).unwrap();
        let script = elements_first(vm, &[selected]).unwrap();
        assert_eq!(
            s_of!(vm, element_data(vm, &[script])),
            "window.answer = 42;"
        );

        let selector = s(vm, "input");
        let selected = document_select(vm, &[doc, selector]).unwrap();
        let input = elements_first(vm, &[selected]).unwrap();
        assert_eq!(s_of!(vm, element_val(vm, &[input])), "yes");

        let selector = s(vm, "textarea");
        let selected = document_select(vm, &[doc, selector]).unwrap();
        let textarea = elements_first(vm, &[selected]).unwrap();
        assert_eq!(s_of!(vm, element_val(vm, &[textarea])), "hello");
    });
}

#[test]
fn elements_first_last_get() {
    with_vm(|vm| {
        let html = "<ul><li>1</li><li>2</li><li>3</li></ul>";
        let doc = doc_of(vm, html, None);
        let sel_li = s(vm, "li");
        let lis = document_select(vm, &[doc, sel_li]).unwrap();

        let first = elements_first(vm, &[lis]).unwrap();
        assert_eq!(s_of!(vm, element_text(vm, &[first])), "1");

        let last = elements_last(vm, &[lis]).unwrap();
        assert_eq!(s_of!(vm, element_text(vm, &[last])), "3");

        let second = elements_get(vm, &[lis, JValue::Int(1)]).unwrap();
        assert_eq!(s_of!(vm, element_text(vm, &[second])), "2");
    });
}

#[test]
fn attr_abs_hasattr_tag() {
    with_vm(|vm| {
        let html = r#"<a href="/media/5" class="x">Title</a>"#;
        let doc = doc_of(vm, html, Some("https://api.akuma.moe"));
        let sel_a = s(vm, "a");
        let a = element_select_first(vm, &[doc, sel_a]).unwrap();
        assert!(!a.is_null(), "selector must find the anchor");

        let sel_href = s(vm, "href");
        assert_eq!(s_of!(vm, element_attr(vm, &[a, sel_href])), "/media/5");
        let sel_class = s(vm, "class");
        assert!(bool_of(element_has_attr(vm, &[a, sel_class]).unwrap()));
        let sel_missing = s(vm, "missing");
        assert!(!bool_of(element_has_attr(vm, &[a, sel_missing]).unwrap()));

        // abs: resolves against the document base URI.
        let sel_abshref = s(vm, "abs:href");
        assert_eq!(
            s_of!(vm, element_attr(vm, &[a, sel_abshref])),
            "https://api.akuma.moe/media/5"
        );
        // absUrl(name) is the same resolution.
        assert_eq!(
            s_of!(vm, element_abs_url(vm, &[a, sel_href])),
            "https://api.akuma.moe/media/5"
        );
        assert_eq!(s_of!(vm, element_tag_name(vm, &[a])), "a");
    });
}

#[test]
fn abs_attr_trims_leading_whitespace() {
    with_vm(|vm| {
        // Some WordPress themes emit `src=" https://host/img.jpg"`; the
        // whitespace must not leak into the resolved URL.
        let html = r#"<img id="i" src=" https://media.example/wp-content/uploads/00.jpg" class="wp-media-chapter-img">"#;
        let doc = doc_of(
            vm,
            html,
            Some("https://media.example/comic/foo/chapter-10/"),
        );
        let sel_img = s(vm, "img");
        let img = element_select_first(vm, &[doc, sel_img]).unwrap();
        let sel_abs = s(vm, "abs:src");
        assert_eq!(
            s_of!(vm, element_attr(vm, &[img, sel_abs])),
            "https://media.example/wp-content/uploads/00.jpg"
        );
    });
}

#[test]
fn abs_attr_without_base_stays_raw() {
    with_vm(|vm| {
        let html = r#"<a href="/media/5">Title</a>"#;
        let doc = doc_of(vm, html, None);
        let sel_a = s(vm, "a");
        let a = element_select_first(vm, &[doc, sel_a]).unwrap();
        let sel_abs = s(vm, "abs:href");
        assert_eq!(s_of!(vm, element_attr(vm, &[a, sel_abs])), "/media/5");
    });
}

#[test]
fn text_drops_script_style() {
    with_vm(|vm| {
        let html = "<div>keep <script>drop()</script><style>.x {}</style> <p> tail </p></div>";
        let doc = doc_of(vm, html, None);
        let sel_div = s(vm, "div");
        let div = element_select_first(vm, &[doc, sel_div]).unwrap();
        assert_eq!(s_of!(vm, element_text(vm, &[div])), "keep tail");
        // own_text() is the raw immediate text: script/style nodes are kept
        // and whitespace is preserved verbatim (dom_query semantics).
        assert_eq!(s_of!(vm, element_own_text(vm, &[div])), "keep  ");
    });
}

#[test]
fn children_parent_html() {
    with_vm(|vm| {
        let html = "<ul><li>1</li><li>2</li></ul>";
        let doc = doc_of(vm, html, None);
        let sel_ul = s(vm, "ul");
        let ul = element_select_first(vm, &[doc, sel_ul]).unwrap();
        let ch = element_children(vm, &[ul]).unwrap();
        assert_eq!(int_of(elements_size(vm, &[ch]).unwrap()), 2);

        let li0 = elements_first(vm, &[ch]).unwrap();
        let parent = element_parent(vm, &[li0]).unwrap();
        assert_eq!(s_of!(vm, element_tag_name(vm, &[parent])), "ul");

        let inner = s_of!(vm, element_html(vm, &[ul]));
        assert!(inner.contains("<li>1</li>") && inner.contains("<li>2</li>"));
        let outer = s_of!(vm, element_outer_html(vm, &[ul]));
        assert!(outer.starts_with("<ul>") && outer.ends_with("</ul>"));
    });
}

#[test]
fn parse_location_title_parents_and_previous_sibling() {
    with_vm(|vm| {
        let html = s(
            vm,
            "<html><head><title>Example</title></head><body><main><p>one</p>text<p>two</p></main></body></html>",
        );
        let base = s(vm, "https://example.test/path");
        let doc = jsoup_parse_string(vm, &[html, base]).unwrap();
        assert_eq!(
            s_of!(vm, document_location(vm, &[doc])),
            "https://example.test/path"
        );
        assert_eq!(s_of!(vm, document_title(vm, &[doc])), "Example");

        let selector = s(vm, "p");
        let paragraphs = document_select(vm, &[doc, selector]).unwrap();
        let second = elements_get(vm, &[paragraphs, JValue::Int(1)]).unwrap();
        let previous = element_sibling(vm, &[second], true).unwrap();
        assert_eq!(s_of!(vm, element_text(vm, &[previous])), "one");

        let parents = element_parents(vm, &[second]).unwrap();
        assert!(int_of(elements_size(vm, &[parents]).unwrap()) >= 3);
        let first_parent = elements_first(vm, &[parents]).unwrap();
        assert_eq!(s_of!(vm, element_tag_name(vm, &[first_parent])), "main");
    });
}

#[test]
fn select_includes_self_when_matching() {
    with_vm(|vm| {
        let html = "<div><p>a</p><span>b</span></div>";
        let doc = doc_of(vm, html, None);
        let sel_div = s(vm, "div");
        let div = element_select_first(vm, &[doc, sel_div]).unwrap();
        // Selecting "div" from the div includes the element itself.
        let divs = element_select(vm, &[div, sel_div]).unwrap();
        assert_eq!(int_of(elements_size(vm, &[divs]).unwrap()), 1);
        let sel_span = s(vm, "span");
        let spans = element_select(vm, &[div, sel_span]).unwrap();
        assert_eq!(int_of(elements_size(vm, &[spans]).unwrap()), 1);
        // No match: first() -> null.
        let sel_footer = s(vm, "footer");
        let none = element_select_first(vm, &[doc, sel_footer]).unwrap();
        assert!(none.is_null());
    });
}

#[test]
fn elements_each_text_and_attr() {
    with_vm(|vm| {
        let html = r#"<a href="/a">A</a><a href="/b">B</a>"#;
        let doc = doc_of(vm, html, Some("https://api.example.com"));
        let sel_a = s(vm, "a");
        let links = document_select(vm, &[doc, sel_a]).unwrap();

        assert_eq!(list_of!(vm, elements_each_text(vm, &[links])), ["A", "B"]);
        let sel_href = s(vm, "href");
        assert_eq!(
            list_of!(vm, elements_each_attr(vm, &[links, sel_href])),
            ["/a", "/b"]
        );
        let sel_abs = s(vm, "abs:href");
        assert_eq!(
            list_of!(vm, elements_each_attr(vm, &[links, sel_abs])),
            ["https://api.example.com/a", "https://api.example.com/b"]
        );
        // elements.attr() returns the first present value.
        assert_eq!(s_of!(vm, elements_attr(vm, &[links, sel_href])), "/a");
    });
}

#[test]
fn contains_normalization() {
    assert_eq!(
        normalize_contains(":contains(Video) a"),
        r#":contains("Video") a"#
    );
    assert_eq!(
        normalize_contains(":contains(\"Video\") a"),
        r#":contains("Video") a"#
    );
    assert_eq!(normalize_contains("div > p"), "div > p");
    assert_eq!(
        normalize_contains("a:contains(x) b"),
        r#"a:contains("x") b"#
    );
}

#[test]
fn parse_string_preserves_explicit_base_uri() {
    with_vm(|vm| {
        let html = s(vm, r#"<div class="x"><a href="/img/1">pix</a></div>"#);
        let base = s(vm, "https://api.akuma.moe/media/5");
        let doc = jsoup_parse_string(vm, &[html, base]).unwrap();
        let sel_x = s(vm, "div.x");
        let div = element_select_first(vm, &[doc, sel_x]).unwrap();
        let sel_a = s(vm, "a");
        let a = element_select_first(vm, &[div, sel_a]).unwrap();
        let sel_href = s(vm, "href");
        assert_eq!(
            s_of!(vm, element_abs_url(vm, &[a, sel_href])),
            "https://api.akuma.moe/img/1"
        );
    });
}

#[test]
fn empty_selection() {
    with_vm(|vm| {
        let doc = doc_of(vm, "<html><body></body></html>", None);
        let sel_p = s(vm, "p");
        let els = document_select(vm, &[doc, sel_p]).unwrap();
        assert!(bool_of(elements_is_empty(vm, &[els]).unwrap()));
        assert_eq!(int_of(elements_size(vm, &[els]).unwrap()), 0);
        assert!(elements_first(vm, &[els]).unwrap().is_null());
        assert!(elements_last(vm, &[els]).unwrap().is_null());
    });
}

#[test]
fn absolute_urls_match_jsoup_for_document_and_html_bases() {
    with_vm(|vm| {
        let location = "https://example.test/catalog/item.html?x=2";
        for (head, source, expected) in [
            ("", "?v=1", "https://example.test/catalog/item.html?v=1"),
            (
                "",
                "../video/file.m3u8",
                "https://example.test/video/file.m3u8",
            ),
            (
                "",
                "#season",
                "https://example.test/catalog/item.html?x=2#season",
            ),
            ("", "//cdn.example/a", "https://cdn.example/a"),
            ("", "", location),
            (
                "<base href='../assets/'>",
                "clip.mp4",
                "https://example.test/assets/clip.mp4",
            ),
            (
                "<base href='../assets/'>",
                "?v=1",
                "https://example.test/assets/?v=1",
            ),
        ] {
            let doc = doc_of(
                vm,
                &format!("{head}<iframe id='pf' src='{source}'>"),
                Some(location),
            );
            let selector = s(vm, "iframe#pf[src]");
            let frame = element_select_first(vm, &[doc, selector]).unwrap();
            let src = s(vm, "src");
            assert_eq!(s_of!(vm, element_abs_url(vm, &[frame, src])), expected);
            let missing = s(vm, "poster");
            assert_eq!(s_of!(vm, element_abs_url(vm, &[frame, missing])), "");
            assert_eq!(s_of!(vm, document_location(vm, &[doc])), location);
        }
    });
}

#[test]
fn data_predicate_selects_raw_script_not_visible_text() {
    with_vm(|vm| {
        let doc = doc_of(
            vm,
            "<div>marker</div><script>skip()</script><script>MARKER(42)</script>",
            None,
        );
        let selector = s(vm, "script:containsData(marker)");
        let matches = document_select(vm, &[doc, selector]).unwrap();
        let first = elements_first(vm, &[matches]).unwrap();
        assert_eq!(s_of!(vm, element_data(vm, &[first])), "MARKER(42)");
        let (doc_ref, _) = document_matches(vm, doc, "script").unwrap();
        let root = doc_ref.document().root().id;
        let found = select_first_at(vm, doc_ref, root, "script:containsData(marker)").unwrap();
        assert_eq!(s_of!(vm, element_data(vm, &[found])), "MARKER(42)");
        let (_, ids) = document_matches(vm, doc, "div:containsData(marker)").unwrap();
        assert!(ids.is_empty());
    });
}

#[test]
fn script_html_preserves_json_with_literal_ampersands() {
    with_vm(|vm| {
        let data = r#"["a#&b&&c<>d&amp;e"]"#;
        let doc = doc_of(
            vm,
            &format!("<script type='application/json'>{data}</script>"),
            None,
        );
        let selector = s(vm, "script[type=application/json]");
        let selected = document_select(vm, &[doc, selector]).unwrap();
        let script = elements_first(vm, &[selected]).unwrap();
        assert_eq!(s_of!(vm, element_html(vm, &[script])), data);
        assert_eq!(s_of!(vm, elements_html(vm, &[selected])), data);
    });
}

#[test]
fn elements_html_combines_inner_markup_and_keeps_normal_text_escaped() {
    with_vm(|vm| {
        let doc = doc_of(vm, "<div>x &amp; y</div><div><b>z</b></div>", None);
        let selector = s(vm, "div");
        let selected = document_select(vm, &[doc, selector]).unwrap();
        assert_eq!(
            s_of!(vm, elements_html(vm, &[selected])),
            "x &amp; y\n<b>z</b>"
        );
    });
}

#[test]
fn unwrap_moves_nodes_in_order_and_keeps_element_indexes() {
    with_vm(|vm| {
        let doc = doc_of(
            vm,
            "<div><b>A</b><span>before<i>B</i>after</span><em>C</em></div>",
            None,
        );
        let selector = s(vm, "span");
        let span = element_select_first(vm, &[doc, selector]).unwrap();
        let parent = element_parent(vm, &[span]).unwrap();
        let first = unwrap_element(vm, &[span]).unwrap();
        assert!(!first.is_null_ref());
        assert_eq!(
            s_of!(vm, element_html(vm, &[parent])),
            "<b>A</b>before<i>B</i>after<em>C</em>"
        );
        let selector = s(vm, "i");
        let italic = element_select_first(vm, &[doc, selector]).unwrap();
        assert_eq!(siblings(vm, &[italic], true).unwrap(), JValue::Int(1));
    });
}

#[test]
fn output_settings_apply_to_existing_nodes_without_touching_inline_markup() {
    with_vm(|vm| {
        let doc = doc_of(vm, "<div><p>a</p><p>b</p></div>", None);
        let selector = s(vm, "div");
        let el = element_select_first(vm, &[doc, selector]).unwrap();
        let settings = vm
            .invoke_virtual_args(
                doc,
                "outputSettings",
                "()Lorg/jsoup/nodes/Document$OutputSettings;",
                vec![],
            )
            .unwrap();
        for (flag, html) in [(1, "<p>a</p>\n<p>b</p>"), (0, "<p>a</p><p>b</p>")] {
            vm.invoke_virtual_args(
                settings,
                "prettyPrint",
                "(Z)Lorg/jsoup/nodes/Document$OutputSettings;",
                vec![JValue::Int(flag)],
            )
            .unwrap();
            assert_eq!(s_of!(vm, element_html(vm, &[el])), html);
        }
    });
}

#[test]
fn jsoup_connect_uses_host_transport_and_respects_response_options() {
    with_vm(|vm| {
        vm.http = Some(std::rc::Rc::new(|r| {
            assert_eq!(r.method, "GET");
            assert_eq!(r.url, "https://fixture.invalid/page");
            assert_eq!(r.follow_redirects, Some(false));
            assert_eq!(r.read_timeout_ms, Some(1275));
            assert!(r
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("User-Agent") && v == "Fixture"));
            let mut response = http::HttpResp::ok("<title>First</title><title>Second</title>");
            response.code = 404;
            Ok(response)
        }));
        let url = s(vm, "https://fixture.invalid/page");
        let c = vm
            .invoke_static(
                "Lorg/jsoup/Jsoup;",
                "connect",
                "(Ljava/lang/String;)Lorg/jsoup/Connection;",
                vec![url],
            )
            .unwrap();
        let agent = s(vm, "Fixture");
        for (name, ty, value) in [
            ("userAgent", "Ljava/lang/String;", agent),
            ("timeout", "I", JValue::Int(1275)),
            ("followRedirects", "Z", JValue::Int(0)),
            ("maxBodySize", "I", JValue::Int(20)),
        ] {
            assert_eq!(
                vm.invoke_virtual_args(
                    c,
                    name,
                    &format!("({ty})Lorg/jsoup/Connection;"),
                    vec![value]
                )
                .unwrap(),
                c
            );
        }
        let get = "()Lorg/jsoup/nodes/Document;";
        assert!(matches!(
            vm.invoke_virtual(c, "get", get),
            Err(JvmError::Uncaught(_))
        ));
        vm.invoke_virtual_args(
            c,
            "ignoreHttpErrors",
            "(Z)Lorg/jsoup/Connection;",
            vec![JValue::Int(1)],
        )
        .unwrap();
        let doc = vm.invoke_virtual(c, "get", get).unwrap();
        let title = vm
            .invoke_virtual(doc, "title", "()Ljava/lang/String;")
            .unwrap();
        assert_eq!(jstr_of(vm, title), "First");
        let selector = s(vm, "title");
        let elements = document_select(vm, &[doc, selector]).unwrap();
        assert_eq!(elements_size(vm, &[elements]).unwrap(), JValue::Int(1));
    });
}

#[test]
fn jsoup_connect_validates_before_dispatch_and_propagates_transport_failure() {
    with_vm(|vm| {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = calls.clone();
        vm.http = Some(std::rc::Rc::new(move |r| {
            seen.set(seen.get() + 1);
            assert_eq!(r.follow_redirects, Some(true));
            Err(http::TransportFailure::Network)
        }));
        let invalid = s(vm, "file:///test");
        assert!(matches!(
            connection::connect(vm, &[invalid]),
            Err(NatErr::Throw(_))
        ));
        let url = s(vm, "https://fixture.invalid/icons");
        let c = connection::connect(vm, &[url]).unwrap();
        let bad = s(vm, "agent\r\nInjected: true");
        assert!(matches!(
            connection::agent(vm, &[c, bad]),
            Err(NatErr::Throw(_))
        ));
        assert!(matches!(
            connection::option(vm, &[c, JValue::Int(-1)], "limit"),
            Err(NatErr::Throw(_))
        ));
        assert_eq!(calls.get(), 0);
        assert!(matches!(connection::get(vm, &[c]), Err(NatErr::Throw(_))));
        assert_eq!(calls.get(), 1);
    });
}

#[test]
fn jsoup_connect_response_is_reusable_and_honors_content_and_header_policy() {
    with_vm(|vm| {
        vm.http = Some(std::rc::Rc::new(|r| {
            assert_eq!(r.headers, vec![("x-value".to_owned(), "two".to_owned())]);
            let mut response = http::HttpResp::ok("sample json");
            response.headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
            Ok(response)
        }));
        let url = s(vm, "https://fixture.invalid/json");
        let c = connection::connect(vm, &[url]).unwrap();
        for (k, v) in [("X-Value", "one"), ("x-value", "two")] {
            let key = s(vm, k);
            let value = s(vm, v);
            vm.invoke_virtual_args(
                c,
                "header",
                "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/Connection;",
                vec![key, value],
            )
            .unwrap();
        }
        let sig = "()Lorg/jsoup/Connection$Response;";
        assert!(vm.invoke_virtual(c, "execute", sig).is_err());
        vm.invoke_virtual_args(
            c,
            "ignoreContentType",
            "(Z)Lorg/jsoup/Connection;",
            vec![JValue::Int(1)],
        )
        .unwrap();
        let response = vm.invoke_virtual(c, "execute", sig).unwrap();
        vm.http = None;
        for _ in 0..2 {
            let body = vm
                .invoke_virtual(response, "body", "()Ljava/lang/String;")
                .unwrap();
            assert_eq!(jstr_of(vm, body), "sample json");
        }
    })
}
