//! Merge descendant labels and selection into semantic controls, independent of renderer.
use super::*;

pub(super) fn finish(vm: &mut Vm, view: JValue) {
    merge(vm, view, 0);
}

pub(super) fn finish_dialog(vm: &mut Vm, dialog: JValue) {
    finish(vm, dialog);
    if let Some(heading) = first_label(vm, dialog, 0) {
        set(vm, dialog, "text", get(vm, heading, "text"));
        set(vm, heading, "visibility", JValue::Int(8));
    }
}

pub(super) fn first_label(vm: &Vm, value: JValue, depth: usize) -> Option<JValue> {
    if depth > 20 {
        return None;
    }
    if text(vm, get(vm, value, "kind")) == "label" && !get(vm, value, "text").is_null_ref() {
        return Some(value);
    }
    list(vm, get(vm, value, "children"))
        .into_iter()
        .find_map(|child| first_label(vm, child, depth + 1))
}
fn labels(vm: &Vm, value: JValue, depth: usize, output: &mut Vec<String>) {
    if depth > 20 || text(vm, get(vm, value, "kind")) == "password" {
        return;
    }
    let title = text(vm, get(vm, value, "text"));
    if !title.is_empty() {
        output.push(title);
        return;
    }
    for child in list(vm, get(vm, value, "children")) {
        labels(vm, child, depth + 1, output);
    }
}
fn merge(vm: &mut Vm, value: JValue, depth: usize) {
    if depth > 20 {
        return;
    }
    let children = list(vm, get(vm, value, "children"));
    for child in &children {
        merge(vm, *child, depth + 1);
    }
    let toggles: Vec<_> = children
        .iter()
        .copied()
        .filter(|child| text(vm, get(vm, *child, "kind")) == "toggle")
        .collect();
    if let [toggle] = toggles.as_slice() {
        if text(vm, get(vm, *toggle, "text")).is_empty() {
            let labels: Vec<_> = children
                .iter()
                .copied()
                .filter(|child| {
                    text(vm, get(vm, *child, "kind")) == "label"
                        && get(vm, *child, "click").is_null_ref()
                        && text(vm, get(vm, *child, "text"))
                            .chars()
                            .any(char::is_alphanumeric)
                })
                .collect();
            let title = labels
                .iter()
                .map(|label| text(vm, get(vm, *label, "text")))
                .collect::<Vec<_>>()
                .join("\n");
            string(vm, *toggle, "text", &title);
            for label in labels {
                set(vm, label, "visibility", JValue::Int(8));
            }
        }
    }
    let has_action =
        !get(vm, value, "click").is_null_ref() || !get(vm, value, "composeChange").is_null_ref();
    if has_action && text(vm, get(vm, value, "text")).is_empty() {
        let mut titles = vec![];
        for child in &children {
            labels(vm, *child, 0, &mut titles);
        }
        // Decorative glyphs do not replace the text of a labelled control.
        let words: Vec<_> = titles
            .iter()
            .filter(|title| title.chars().any(char::is_alphanumeric))
            .cloned()
            .collect();
        let title = if words.is_empty() {
            titles.join(" ")
        } else {
            words.join("\n")
        };
        string(vm, value, "text", &title);
        if let Some(selected) = children
            .iter()
            .find(|child| text(vm, get(vm, **child, "kind")) == "choice")
        {
            set(vm, value, "checked", get(vm, *selected, "checked"));
            string(vm, value, "kind", "choice");
        }
    }
}
