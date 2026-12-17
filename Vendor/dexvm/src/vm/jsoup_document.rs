//! Parsed read-only HTML trees are interchangeable with their original input.
//! A mutable tree owns its node identities for the rest of its lifetime.
use dom_query::Document;
use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};

#[derive(Clone, Default)]
pub(crate) struct DocumentCache(Rc<RefCell<Weak<RefCell<DocumentState>>>>);

impl DocumentCache {
    pub(crate) fn evict(&self) {
        if let Some(state) = self.0.take().upgrade() {
            release_tree(&state);
        }
    }
}

enum DocumentState {
    Parsed(Rc<Document>),
    Original {
        html: String,
        tree: Option<Rc<Document>>,
        cache: DocumentCache,
    },
}

fn release_tree(state: &RefCell<DocumentState>) {
    if let DocumentState::Original { tree, .. } = &mut *state.borrow_mut() {
        tree.take();
    }
}

#[derive(Clone)]
pub struct JsoupDocRef {
    state: Rc<RefCell<DocumentState>>,
    pub base: Option<String>,
    pub(crate) pretty_print: Rc<std::cell::Cell<bool>>,
    html_base: Rc<OnceCell<Option<String>>>,
    pub(crate) override_base: Rc<RefCell<Option<String>>>,
}

impl std::fmt::Debug for JsoupDocRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JsoupDoc({:p})", Rc::as_ptr(&self.state))
    }
}

impl JsoupDocRef {
    pub fn new(document: Document) -> Self {
        Self {
            state: Rc::new(RefCell::new(DocumentState::Parsed(Rc::new(document)))),
            base: None,
            pretty_print: Default::default(),
            html_base: Default::default(),
            override_base: Default::default(),
        }
    }

    pub(crate) fn from_html(html: String, cache: &DocumentCache) -> Self {
        Self {
            state: Rc::new(RefCell::new(DocumentState::Original {
                html,
                tree: None,
                cache: cache.clone(),
            })),
            base: None,
            pretty_print: Default::default(),
            html_base: Default::default(),
            override_base: Default::default(),
        }
    }

    pub(crate) fn document(&self) -> Rc<Document> {
        let document = match &mut *self.state.borrow_mut() {
            DocumentState::Parsed(document) => document.clone(),
            DocumentState::Original { html, tree, cache } => {
                if let Some(document) = tree {
                    return document.clone();
                }
                let previous = cache.0.replace(Rc::downgrade(&self.state));
                if let Some(previous) = previous.upgrade() {
                    if !Rc::ptr_eq(&previous, &self.state) {
                        release_tree(&previous);
                    }
                }
                // Replaying identical immutable input preserves the parser's node insertion order.
                tree.insert(Rc::new(Document::from(html.as_str()))).clone()
            }
        };
        self.html_base
            .get_or_init(|| document.base_uri().map(|base| base.to_string()));
        document
    }

    pub(crate) fn html_base(&self) -> Option<&str> {
        if self.html_base.get().is_none() {
            self.document();
        }
        self.html_base.get().and_then(Option::as_deref)
    }

    pub(crate) fn mutable_document(&self) -> Rc<Document> {
        let document = self.document();
        *self.state.borrow_mut() = DocumentState::Parsed(document.clone());
        document
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eviction_preserves_node_handles_and_mutations() {
        let cache = DocumentCache::default();
        let first = JsoupDocRef::from_html("<main><p>First</p></main>".into(), &cache);
        let second = JsoupDocRef::from_html("<main>Second</main>".into(), &cache);
        let tree = first.document();
        let node = tree.select("p").nodes()[0].id;
        let weak = Rc::downgrade(&tree);
        drop(tree);
        second.document();
        assert!(weak.upgrade().is_none());
        assert_eq!(first.document().select("p").nodes()[0].id, node);
        let alias = first.clone();
        first
            .mutable_document()
            .select("p")
            .set_attr("id", "edited");
        second.document();
        let last_tree = Rc::downgrade(&second.document());
        cache.evict();
        assert!(last_tree.upgrade().is_none());
        assert_eq!(
            second.document().select("main").text().to_string(),
            "Second"
        );
        assert_eq!(alias.document().select("#edited").nodes()[0].id, node);
    }
}
