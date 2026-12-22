//! Shim declarations for optional libraries and shared support types.

use super::*;

pub(super) const JSOUP: &[ShimDef] = shim_classes! {
    feature = "jsoup" => {
        shim!("Lcom/fleeksoft/ksoup/Ksoup;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("INSTANCE", "Lcom/fleeksoft/ksoup/Ksoup;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lcom/fleeksoft/ksoup/Ksoup;").expect("registered Ksoup");
                JValue::Obj(vm.alloc_with_payload(class, None))
            }))
        ]),
        shim!(class "Lcom/fleeksoft/ksoup/nodes/Document;"),
        shim!(class "Lcom/fleeksoft/ksoup/select/Elements;"),
        shim!(interface "Lorg/jsoup/Connection;"),
        shim!(interface "Lorg/jsoup/Connection$Response;"),
        shim!(class "Lorg/jsoup/helper/HttpConnection$Response;" implements ["Lorg/jsoup/Connection$Response;"] fields {
            body: "Ljava/lang/String;"; url: "Ljava/lang/String;"; status: int;
        }),
        shim!(class "Lorg/jsoup/helper/HttpConnection;" implements ["Lorg/jsoup/Connection;"] fields {
            url: "Ljava/lang/String;"; anyContent: int; timeout: int;
            limit: int; follow: int; ignore: int;
        }),
        shim!(class "Lorg/jsoup/Jsoup;"),
        shim!(class "Lorg/jsoup/nodes/Document$OutputSettings;"),
        shim!(class "Lorg/jsoup/nodes/Document;" extends "Lorg/jsoup/nodes/Element;"),
        shim!(class "Lorg/jsoup/nodes/Element;"),
        shim!(class "Lorg/jsoup/select/Nodes;" extends "Ljava/util/ArrayList;"),
        shim!(class "Lorg/jsoup/select/Elements;" extends "Lorg/jsoup/select/Nodes;"),
    }
};

pub(super) const LIFECYCLE: &[ShimDef] = shim_classes! {
    all() => {
        shim!(class "Landroidx/lifecycle/LiveData;" flags (ACC_ABSTRACT)),
        shim!(class "Landroidx/lifecycle/MutableLiveData;" extends "Landroidx/lifecycle/LiveData;"),
        shim!(interface "Landroidx/lifecycle/LifecycleOwner;"),
    }
};

pub(super) const JSOUP_COMPAT: &[ShimDef] = shim_classes! {
    feature = "jsoup" => {
        // audit gap shim classes (jsoup)
        shim!(class "Lorg/jsoup/helper/Validate;"),
        shim!(class "Lorg/jsoup/nodes/Attribute;"),
        shim!(class "Lorg/jsoup/nodes/Attributes;" implements ["Ljava/lang/Iterable;"]),
        shim!(class "Lorg/jsoup/nodes/Entities;"),
        shim!(class "Lorg/jsoup/nodes/Node;"),
        shim!(class "Lorg/jsoup/nodes/TextNode;" extends "Lorg/jsoup/nodes/Node;"),
        shim!(class "Lorg/jsoup/parser/Parser;"),
        shim!(class "Lorg/jsoup/parser/Tag;"),
        shim!(class "Lorg/jsoup/safety/Safelist;"),
        shim!(class "Lorg/jsoup/select/Collector;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Class;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Id;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Tag;"),
        shim!(class "Lorg/jsoup/select/QueryParser;"),
    }
};

pub(super) const RX_CORE: &[ShimDef] = shim_classes! {
    feature = "rx" => {
        shim!(class "Lrx/Single;"),
    }
};

pub(super) const STRING_WRITER: &[ShimDef] = shim_classes! {
    all() => {
        shim!(class "Ljava/io/StringWriter;" extends "Ljava/io/Writer;"),
    }
};

pub(super) const RX_COMPAT: &[ShimDef] = shim_classes! {
    feature = "rx" => {
        shim!(class "Lrx/Subscription;"),
    }
};
