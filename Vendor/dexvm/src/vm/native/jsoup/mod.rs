//! org.jsoup host shims on top of dom_query.

use super::*;
use dom_query::{Document, Matcher, NodeId, NodeRef, Selection};

use crate::vm::object::JsoupDocRef;

mod connection;
mod selectors;
use selectors::*;
mod document;
use document::*;
mod nodes;
use nodes::*;
mod elements;
use elements::*;
mod html;
use html::*;
mod mutation;
use mutation::*;

// The jsoup compatibility layer follows rakuyomi's html_element.rs.

pub(crate) fn validate_not_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    if s.is_empty() {
        return Err(iae(vm, "String must not be empty"));
    }
    Ok(JValue::Null)
}

pub(crate) fn validate_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0] == JValue::Null {
        return Err(iae(vm, "Object must not be null"));
    }
    Ok(JValue::Null)
}

pub(crate) fn evaluator_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(crate) const JSOUP_TABLE: &[NativeEntry] = binding_table! {
    ["Lorg/jsoup/select/Elements;"] instance "append" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_append;
    ["Lorg/jsoup/nodes/Document;"]
        instance "outputSettings" "()Lorg/jsoup/nodes/Document$OutputSettings;" => |vm,a| {
            let doc = doc_of(vm,a[0])?;
            alloc(vm,"Lorg/jsoup/nodes/Document$OutputSettings;",Native::JsoupDoc(doc))
        };
    ["Lorg/jsoup/nodes/Document$OutputSettings;"]
        instance "prettyPrint" "(Z)Lorg/jsoup/nodes/Document$OutputSettings;" => |vm,a| {
            doc_of(vm,a[0])?.pretty_print.set(a[1].as_int()!=0);
            Ok(a[0])
        };
        instance "prettyPrint" "()Z" => |vm,a| {
            Ok(JValue::Int(i32::from(doc_of(vm,a[0])?.pretty_print.get())))
        };
    ["Lorg/jsoup/nodes/Node;"] instance "childNodes" "()Ljava/util/List;" => element_child_nodes;
    ["Lorg/jsoup/nodes/Element;"]
        instance "unwrap" "()Lorg/jsoup/nodes/Node;" => unwrap_element;
        instance "elementSiblingIndex" "()I" => |vm,a| siblings(vm,a,true);
        instance "siblingElements" "()Lorg/jsoup/select/Elements;" => |vm,a| siblings(vm,a,false);
        instance "childrenSize" "()I" => |vm,a| {
            let (doc,id) = element_payload(vm,a[0])?;
            let count = node_ref_of(&doc.document(),id).element_children().len();
            Ok(JValue::Int(count as i32))
        };
        instance "removeAttr" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => |vm,a| {
            let (doc,id) = element_payload(vm,a[0])?;
            let name = jstr(vm,a[1])?;
            node_ref_of(&doc.mutable_document(),id).remove_attr(&name);
            Ok(a[0])
        };
    ["Lorg/jsoup/select/Elements;"] instance "parents" "()Lorg/jsoup/select/Elements;" => collection_parents;
    ["Lorg/jsoup/nodes/Document;"]
        instance "<init>" "(Ljava/lang/String;)V" => |vm,a| {
            let mut doc = JsoupDocRef::new(Document::default());
            doc.base = Some(jstr(vm,a[1])?);
            vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::JsoupDoc(doc));
            Ok(JValue::Null)
        };
    ["Lcom/fleeksoft/ksoup/Ksoup;"]
        static "parse$default" "(Lcom/fleeksoft/ksoup/Ksoup;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Lcom/fleeksoft/ksoup/nodes/Document;" => ksoup_parse;
        instance "parse" "(Ljava/lang/String;Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Document;" => ksoup_parse;
    ["Lcom/fleeksoft/ksoup/nodes/Document;"] instance "selectFirst" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Element;" => ksoup_first;
        instance "title" "()Ljava/lang/String;" => document_title;
    ["Lcom/fleeksoft/ksoup/nodes/Element;"]
        instance "selectFirst" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Element;" => ksoup_first;
        instance "select" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/select/Elements;" => ksoup_select;
        instance "ownText" "()Ljava/lang/String;" => element_own_text;
        instance "outerHtml" "()Ljava/lang/String;" => element_outer_html;
        instance "nextElementSibling" "()Lcom/fleeksoft/ksoup/nodes/Element;" => |vm, args| sibling_as(vm, args, false, "Lcom/fleeksoft/ksoup/nodes/Element;");
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => element_attr;
        instance "text" "()Ljava/lang/String;" => element_text;
    ["Lcom/fleeksoft/ksoup/select/Elements;"]
        instance "isEmpty" "()Z" => elements_is_empty;
        instance "iterator" "()Ljava/util/Iterator;" => ksoup_iterator;
        instance "size" "()I" => elements_size;
    ["Lcom/fleeksoft/ksoup/nodes/Document;"] instance "select" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/select/Elements;" => ksoup_select;
    ["Lcom/fleeksoft/ksoup/select/Elements;"] instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => elements_attr;
    ["Lorg/jsoup/nodes/Document;"]
        instance "getElementsByAttribute" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => document_by_attribute;
    ["Lorg/jsoup/Connection$Response;"]
        instance "body" "()Ljava/lang/String;" => |vm,a| connection::field(vm,a[0],"body");
        instance "statusCode" "()I" => |vm,a| connection::field(vm,a[0],"status");
        instance "parse" "()Lorg/jsoup/nodes/Document;" => connection::parse;
    ["Lorg/jsoup/Connection;"]
        instance "execute" "()Lorg/jsoup/Connection$Response;" => connection::execute;
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/Connection;" => connection::header;
        instance "ignoreContentType" "(Z)Lorg/jsoup/Connection;" => |vm,a| connection::option(vm,a,"anyContent");
        instance "userAgent" "(Ljava/lang/String;)Lorg/jsoup/Connection;" => connection::agent;
        instance "timeout" "(I)Lorg/jsoup/Connection;" => |vm,a| connection::option(vm,a,"timeout");
        instance "maxBodySize" "(I)Lorg/jsoup/Connection;" => |vm,a| connection::option(vm,a,"limit");
        instance "followRedirects" "(Z)Lorg/jsoup/Connection;" => |vm,a| connection::option(vm,a,"follow");
        instance "ignoreHttpErrors" "(Z)Lorg/jsoup/Connection;" => |vm,a| connection::option(vm,a,"ignore");
        instance "get" "()Lorg/jsoup/nodes/Document;" => connection::get;
    ["Lorg/jsoup/Jsoup;"]
        static "connect" "(Ljava/lang/String;)Lorg/jsoup/Connection;" => connection::connect;
    ["Lorg/jsoup/Jsoup;"]
        static "parse" "(Ljava/io/InputStream;Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_stream;
        static "parse" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_string;
        static "parse" "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => |vm, args| {
            let base = new_str(vm, "");
            jsoup_parse_string(vm, &[args[0], base])
        };
        static "parseBodyFragment" "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_body_fragment;
        static "parseBodyFragment" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_body_fragment;
    ["Lorg/jsoup/nodes/Document;"]
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => document_select;
        instance "text" "()Ljava/lang/String;" => document_text;
        instance "location" "()Ljava/lang/String;" => document_location;
        instance "title" "()Ljava/lang/String;" => document_title;
    ["Lorg/jsoup/nodes/Element;"]
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => element_select;
        instance "selectFirst" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_select_first;
        instance "text" "()Ljava/lang/String;" => element_text;
        instance "data" "()Ljava/lang/String;" => element_data;
        instance "val" "()Ljava/lang/String;" => element_val;
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => element_attr;
        instance "absUrl" "(Ljava/lang/String;)Ljava/lang/String;" => element_abs_url;
        instance "parent" "()Lorg/jsoup/nodes/Element;" => element_parent;
        instance "parents" "()Lorg/jsoup/select/Elements;" => element_parents;
        instance "previousElementSibling" "()Lorg/jsoup/nodes/Element;" => |vm, args| element_sibling(vm, args, true);
        instance "nextElementSibling" "()Lorg/jsoup/nodes/Element;" => |vm, args| element_sibling(vm, args, false);
        instance "children" "()Lorg/jsoup/select/Elements;" => element_children;
        instance "hasAttr" "(Ljava/lang/String;)Z" => element_has_attr;
        instance "id" "()Ljava/lang/String;" => element_id_attr;
        instance "tagName" "()Ljava/lang/String;" => element_tag_name;
        instance "ownText" "()Ljava/lang/String;" => element_own_text;
        instance "html" "()Ljava/lang/String;" => element_html;
        instance "outerHtml" "()Ljava/lang/String;" => element_outer_html;
    ["Lorg/jsoup/select/Elements;"]
        instance "first" "()Lorg/jsoup/nodes/Element;" => elements_first;
        instance "get" ["(I)Lorg/jsoup/nodes/Element;", "(I)Ljava/lang/Object;"] => elements_get;
        instance "size" "()I" => elements_size;
        instance "isEmpty" "()Z" => elements_is_empty;
        instance "iterator" "()Ljava/util/Iterator;" => |vm, args| {
            let values = coll_elems(vm, args[0])?;
            let list = list_alloc(vm, values)?;
            list_iterator(vm, &[list])
        };
        instance "text" "()Ljava/lang/String;" => elements_text;
        instance "last" "()Lorg/jsoup/nodes/Element;" => elements_last;
        instance "eachText" "()Ljava/util/List;" => elements_each_text;
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => elements_attr;
        instance "eachAttr" "(Ljava/lang/String;)Ljava/util/List;" => elements_each_attr;
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_select;
    ["Lorg/jsoup/parser/Parser;"]
        static "unescapeEntities" "(Ljava/lang/String;Z)Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let in_attribute = bool_of(vm, args[1]);
            Ok(new_str(vm, &unescape_entities(&s, in_attribute)))
        };
        static "xmlParser" "()Lorg/jsoup/parser/Parser;" => parser_factory;
        static "htmlParser" "()Lorg/jsoup/parser/Parser;" => parser_factory;
    ["Lorg/jsoup/nodes/Entities;"]
        static "unescape" "(Ljava/lang/String;)Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &unescape_entities(&s, false)))
        };
    ["Lorg/jsoup/helper/Validate;"]
        static "notEmpty" "(Ljava/lang/String;)V" => validate_not_empty;
        static "notNull" "(Ljava/lang/Object;)V" => validate_not_null;
    ["Lorg/jsoup/safety/Safelist;"] static "none" "()Lorg/jsoup/safety/Safelist;" => |vm, _| opaque_object(vm, "Lorg/jsoup/safety/Safelist;");
    ["Lorg/jsoup/select/QueryParser;"]
        static "parse" "(Ljava/lang/String;)Lorg/jsoup/select/Evaluator;" => |vm, args| {
            let sel = jstr(vm, args[0])?;
            alloc(vm, "Lorg/jsoup/select/Evaluator;", Native::Str(sel))
        };
    ["Lorg/jsoup/select/Collector;"]
        static "findFirst" "(Lorg/jsoup/select/Evaluator;Lorg/jsoup/nodes/Element;)Lorg/jsoup/nodes/Element;" => collector_find_first;
    ["Lorg/jsoup/select/Evaluator;"]
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
    ["Lorg/jsoup/select/Evaluator$Tag;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/select/Evaluator$Class;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/select/Evaluator$Id;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/nodes/TextNode;"]
        instance "<init>" "(Ljava/lang/String;)V" => textnode_init;
        instance "text" "()Ljava/lang/String;" => textnode_text;
        instance "getWholeText" "()Ljava/lang/String;" => textnode_text;
    ["Lorg/jsoup/nodes/Attribute;"]
        instance "getKey" "()Ljava/lang/String;" => getter!(Pair(k, _) => *k);
        instance "getValue" "()Ljava/lang/String;" => getter!(Pair(_, v) => *v);
    ["Lorg/jsoup/nodes/Attributes;"]
        instance "iterator" "()Ljava/util/Iterator;" => java::list_iterator;
        instance "asList" "()Ljava/util/List;" => |vm, args| {
            require_payload!(vm, args[0] => Native::List(items));
            list_alloc(vm, items.clone())
        };
    ["Lorg/jsoup/nodes/Node;"] instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
    ["Lorg/jsoup/nodes/Document;"] instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
    ["Lorg/jsoup/nodes/Element;"]
        instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
        instance "wholeText" "()Ljava/lang/String;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            let text = whole_text_of(node_ref_of(&doc.document(), id));
            Ok(new_str(vm, &text))
        };
    ["Lorg/jsoup/nodes/Document;"]
        instance "wholeText" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            let text = whole_text_of(doc.document().root());
            Ok(new_str(vm, &text))
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "wholeOwnText" "()Ljava/lang/String;" => element_whole_own_text;
        instance "hasClass" "(Ljava/lang/String;)Z" => element_has_class;
    ["Lorg/jsoup/select/Elements;"]
        instance "hasClass" "(Ljava/lang/String;)Z" => elements_has_class;
        instance "remove" "()Lorg/jsoup/select/Elements;" => elements_remove;
        instance "<init>" "()V" => elements_init;
    ["Lorg/jsoup/nodes/Element;"] instance "child" "(I)Lorg/jsoup/nodes/Element;" => element_child;
    ["Lorg/jsoup/nodes/Document;"]
        instance "body" "()Lorg/jsoup/nodes/Element;" => document_body;
        instance "head" "()Lorg/jsoup/nodes/Element;" => document_head;
    ["Lorg/jsoup/nodes/Element;"]
        instance "select" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let selector = eval_selector_of(vm, args[1])?;
            element_select_impl(vm, args, selector)
        };
    ["Lorg/jsoup/nodes/Document;"]
        instance "select" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let selector = eval_selector_of(vm, args[1])?;
            document_select_impl(vm, args, selector)
        };
    ["Lorg/jsoup/nodes/Element;"] instance "selectFirst" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;" => select_first_eval;
    ["Lorg/jsoup/nodes/Document;"] instance "selectFirst" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;" => select_first_eval;
    ["Lorg/jsoup/nodes/Element;"]
        instance "nextSibling" "()Lorg/jsoup/nodes/Node;" => element_next_sibling_node;
        instance "closest" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_closest;
        instance "attr" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_set_attr;
    ["Lorg/jsoup/select/Elements;"]
        instance "attr" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_set_attr;
        instance "html" "()Ljava/lang/String;" => elements_html;
    ["Lorg/jsoup/nodes/Element;"]
        instance "textNodes" "()Ljava/util/List;" => element_text_nodes;
        instance "childNodes" "()Ljava/util/List;" => element_child_nodes;
        instance "ownerDocument" "()Lorg/jsoup/nodes/Document;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
        };
    ["Lorg/jsoup/nodes/Document;"] instance "createElement" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => document_create_element;
    ["Lorg/jsoup/select/Elements;"] instance "clone" "()Lorg/jsoup/select/Elements;" => elements_clone;
    ["Lorg/jsoup/nodes/Element;"]
        instance "attributes" "()Lorg/jsoup/nodes/Attributes;" => element_attributes;
        instance "remove" "()V" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            node_ref_of(&doc.mutable_document(), id).remove_from_parent();
            Ok(JValue::Null)
        };
        instance "classNames" "()Ljava/util/Set;" => element_class_names;
        instance "className" "()Ljava/lang/String;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            let classes = node_ref_of(&doc.document(), id).class().unwrap_or_default();
            Ok(new_str(vm, classes.trim()))
        };
    ["Lorg/jsoup/select/Elements;"]
        instance "hasText" "()Z" => elements_has_text;
        instance "prepend" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_prepend;
    ["Lorg/jsoup/Jsoup;"]
        static "parse" "(Ljava/lang/String;Ljava/lang/String;Lorg/jsoup/parser/Parser;)Lorg/jsoup/nodes/Document;" =>
            |vm, args| jsoup_parse_string(vm, &[args[0], args[1]]);
        static "clean" "(Ljava/lang/String;Lorg/jsoup/safety/Safelist;)Ljava/lang/String;" => jsoup_clean;
    ["Lorg/jsoup/nodes/Document;"]
        instance "baseUri" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            Ok(new_str(vm, &jsoup_base_uri(&doc)))
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "baseUri" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            Ok(new_str(vm, &jsoup_base_uri(&doc)))
        };
    ["Lorg/jsoup/nodes/Document;"] instance "getElementById" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => document_get_element_by_id;
    ["Lorg/jsoup/select/Elements;"] instance "hasAttr" "(Ljava/lang/String;)Z" => elements_has_attr;
    ["Lorg/jsoup/nodes/Document;"]
        instance "getElementsByClass" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_class(vm, args, false);
    ["Lorg/jsoup/nodes/Element;"]
        instance "getElementsByClass" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_class(vm, args, true);
    ["Lorg/jsoup/nodes/Document;"]
        instance "getElementsByTag" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_tag(vm, args, false);
        instance "setBaseUri" "(Ljava/lang/String;)V" => document_set_base_uri;
    ["Lorg/jsoup/nodes/Element;"]
        instance "append" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_append;
        instance "prepend" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_prepend;
        instance "dataset" "()Ljava/util/Map;" => element_dataset;
        instance "replaceWith" "(Lorg/jsoup/nodes/Node;)V" => element_replace_with;
    ["Lorg/jsoup/select/Elements;"]
        instance "not" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_not;
        instance "next" "()Lorg/jsoup/select/Elements;" => elements_next;
    ["Lorg/jsoup/nodes/Element;"]
        instance "getElementsContainingText" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => element_get_elements_containing_text;
        instance "nextElementSiblings" "()Lorg/jsoup/select/Elements;" => element_next_element_siblings;
        instance "previousElementSiblings" "()Lorg/jsoup/select/Elements;" => element_previous_element_siblings;
    ["Lorg/jsoup/select/Elements;"] instance "selectFirst" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => elements_select_first;
    ["Lorg/jsoup/nodes/Document;"]
        instance "clone" "()Lorg/jsoup/nodes/Document;" => document_clone;
        instance "selectXpath" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            log::warn!("jsoup selectXpath is not supported; returning empty Elements");
            jsoup_elements(vm, doc, Vec::new())
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "clone" "()Lorg/jsoup/nodes/Element;" => element_clone;
        instance "getAllElements" "()Lorg/jsoup/select/Elements;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            elements_matching(vm, doc, id, true, |_| true)
        };
        instance "html" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_set_html;
        instance "is" "(Ljava/lang/String;)Z" => element_is;
        instance "normalName" "()Ljava/lang/String;" => element_normal_name;
        instance "prependElement" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_prepend_element;
        instance "tag" "()Lorg/jsoup/parser/Tag;" => element_tag;
    ["Lorg/jsoup/parser/Tag;"]
        instance "normalName" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
    ["Lorg/jsoup/select/Elements;"] instance "removeFirst" "()Ljava/lang/Object;" => elements_remove_first;
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ksoup_tests {
    use super::*;

    #[test]
    fn ksoup_element_selection_stays_scoped_and_preserves_receiver_types() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let receiver = alloc(&mut vm, "Lcom/fleeksoft/ksoup/Ksoup;", Native::Opaque).unwrap();
        let html = new_str(
            &mut vm,
            "<title>Fixture</title><b>outside</b><div><b>inside</b><i>next</i></div>",
        );
        let base = new_str(&mut vm, "");
        let doc = ksoup_parse(&mut vm, &[receiver, html, base]).unwrap();
        let title = vm
            .invoke_virtual_args(doc, "title", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, title).unwrap(), "Fixture");
        let selector = new_str(&mut vm, "div");
        let div = ksoup_first(&mut vm, &[doc, selector]).unwrap();
        let bold = new_str(&mut vm, "b");
        let first = vm
            .invoke_virtual_args(
                div,
                "selectFirst",
                "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Element;",
                vec![bold],
            )
            .unwrap();
        let text = vm
            .invoke_virtual_args(first, "ownText", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, text).unwrap(), "inside");
        let next = vm
            .invoke_virtual_args(
                first,
                "nextElementSibling",
                "()Lcom/fleeksoft/ksoup/nodes/Element;",
                vec![],
            )
            .unwrap();
        let html = vm
            .invoke_virtual_args(next, "outerHtml", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, html).unwrap(), "<i>next</i>");
        let empty = vm
            .invoke_virtual_args(
                next,
                "select",
                "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/select/Elements;",
                vec![bold],
            )
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(empty, "isEmpty", "()Z", vec![])
                .unwrap(),
            JValue::Int(1)
        );
    }

    #[test]
    fn append_updates_every_selected_node_in_the_original_document() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let html = new_str(&mut vm, "<div></div><div></div>");
        let base = new_str(&mut vm, "");
        let doc = jsoup_parse_string(&mut vm, &[html, base]).unwrap();
        let selector = new_str(&mut vm, "div");
        let parents = document_select(&mut vm, &[doc, selector]).unwrap();
        let child = new_str(&mut vm, "<span>child</span>");
        assert_eq!(
            elements_append(&mut vm, &[parents, child]).unwrap(),
            parents
        );
        let selector = new_str(&mut vm, "div > span");
        let children = document_select(&mut vm, &[doc, selector]).unwrap();
        assert_eq!(elements_size(&mut vm, &[children]).unwrap(), JValue::Int(2));
    }

    #[test]
    fn kotlin_defaults_and_explicit_base_use_the_same_selectors() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let receiver = alloc(&mut vm, "Lcom/fleeksoft/ksoup/Ksoup;", Native::Opaque).unwrap();
        let html = new_str(&mut vm, "<iframe src='/episode'></iframe>");
        let base = new_str(&mut vm, "https://fixture.example/title/");
        let selector = new_str(&mut vm, "iframe");
        for (uri, mask, key, expected) in [
            (JValue::Null, 2, "src", "/episode"),
            (base, 0, "abs:src", "https://fixture.example/episode"),
        ] {
            let doc = ksoup_parse(
                &mut vm,
                &[receiver, html, uri, JValue::Int(mask), JValue::Null],
            )
            .unwrap();
            let nodes = ksoup_select(&mut vm, &[doc, selector]).unwrap();
            let first = ksoup_first(&mut vm, &[doc, selector]).unwrap();
            let iterator = ksoup_iterator(&mut vm, &[nodes]).unwrap();
            let item = vm
                .invoke_virtual_args(iterator, "next", "()Ljava/lang/Object;", vec![])
                .unwrap();
            assert_eq!(elements_size(&mut vm, &[nodes]).unwrap(), JValue::Int(1));
            for element in [first, item] {
                let name = new_str(&mut vm, key);
                let value = element_attr(&mut vm, &[element, name]).unwrap();
                assert_eq!(jstr(&mut vm, value).unwrap(), expected);
            }
            let attr = new_str(&mut vm, key);
            let result = elements_attr(&mut vm, &[nodes, attr]).unwrap();
            assert_eq!(jstr(&mut vm, result).unwrap(), expected);
        }
    }
}
