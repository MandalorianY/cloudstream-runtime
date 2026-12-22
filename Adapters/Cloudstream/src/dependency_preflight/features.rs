//! Conservative feature reachability. An edge is not evidence of execution.
use super::{ReferenceId, Sites};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

type Method = Arc<str>;
type Labels = BTreeSet<&'static str>;

#[derive(Default)]
pub(super) struct Graph {
    pub parents: HashMap<String, String>,
    pub targets: HashMap<ReferenceId, String>,
    pub settings: HashSet<String>,
    pub methods: HashSet<Method>,
    // Concrete objects used for Kotlin callbacks and Android lifecycle dispatch.
    pub objects: HashMap<Method, HashSet<String>>,
    pub initializes: HashMap<Method, HashSet<String>>,
}

impl Graph {
    pub fn ancestors(&self, owner: &str) -> Vec<&str> {
        let mut path = Vec::new();
        let mut next = self.parents.get(owner);
        while let Some(parent) = next {
            if path.len() == 128 || path.contains(&parent.as_str()) {
                break;
            }
            path.push(parent.as_str());
            next = self.parents.get(parent);
        }
        path
    }

    fn root(&self, owner: &str, member: &str) -> Option<&'static str> {
        let (name, signature) = member.split_once('(')?;
        let parents = self.ancestors(owner);
        let suspend = signature.ends_with("Lkotlin/coroutines/Continuation;)Ljava/lang/Object;");
        if parents.contains(&"Lcom/lagradost/cloudstream3/MainAPI;") {
            match name {
                "getMainPage"
                    if signature == ")Ljava/util/List;"
                        || (suspend
                            && signature
                                .starts_with("ILcom/lagradost/cloudstream3/MainPageRequest;")) =>
                {
                    return Some("home")
                }
                "search" if suspend && signature.starts_with("Ljava/lang/String;") => {
                    return Some("search")
                }
                "load" | "loadLinks" | "loadWithDetailsPreview" | "loadSeasonDetails"
                    if suspend && signature.starts_with("Ljava/lang/String;") =>
                {
                    return Some("playback")
                }
                _ => {}
            }
        }
        if name == "getUrl"
            && suspend
            && parents.contains(&"Lcom/lagradost/cloudstream3/utils/ExtractorApi;")
        {
            return Some("playback");
        }
        if parents.iter().any(|parent| {
            matches!(
                *parent,
                "Lcom/lagradost/cloudstream3/plugins/Plugin;"
                    | "Lcom/lagradost/cloudstream3/plugins/BasePlugin;"
            )
        }) {
            return match member {
                "load(Landroid/content/Context;)V" | "load()V" | "<init>()V" => Some("discover"),
                "getOpenSettings()Lkotlin/jvm/functions/Function1;" => Some("settings"),
                _ => None,
            };
        }
        None
    }

    pub fn trace(&self, references: &HashMap<ReferenceId, Sites>) -> HashMap<Method, Labels> {
        let mut initializers = HashMap::new();
        let mut callbacks: HashMap<&str, Vec<&Method>> = HashMap::new();
        let mut queue = VecDeque::new();
        for method in &self.methods {
            let Some((owner, member)) = method.split_once("->") else {
                continue;
            };
            if member == "<clinit>()V" {
                initializers.insert(owner, method);
            }
            if let Some(feature) = self.root(owner, member) {
                queue.push_back((method, feature));
            }
            let name = member.split_once('(').map(|p| p.0).unwrap_or_default();
            if matches!(
                name,
                "invoke"
                    | "invokeSuspend"
                    | "run"
                    | "onCreate"
                    | "onCreateView"
                    | "onViewCreated"
                    | "onCreateDialog"
                    | "onClick"
                    | "onCheckedChanged"
                    | "onItemSelected"
            ) {
                callbacks.entry(owner).or_default().push(method);
                if self.settings.contains(owner) && name == "invoke" {
                    queue.push_back((method, "settings"));
                }
            }
        }
        let mut calls: HashMap<&str, Vec<&Method>> = HashMap::new();
        for (reference, target) in &self.targets {
            if let (Some(sites), Some(callee)) =
                (references.get(reference), self.methods.get(target.as_str()))
            {
                for caller in &sites.callers {
                    calls.entry(caller).or_default().push(callee);
                }
            }
        }
        let mut labels: HashMap<Method, Labels> = HashMap::new();
        let mut initialized = HashSet::new();
        while let Some((method, feature)) = queue.pop_front() {
            if !labels.entry(method.clone()).or_default().insert(feature) {
                continue;
            }
            for callee in calls.get(method.as_ref()).into_iter().flatten() {
                queue.push_back((*callee, feature));
            }
            // A static access may run class initialization without an explicit
            // invocation. Do not treat it as construction of a callback object.
            for owner in self.initializes.get(method).into_iter().flatten() {
                if initialized.insert((owner.as_str(), feature)) {
                    for class in std::iter::once(owner.as_str()).chain(self.ancestors(owner)) {
                        if let Some(initializer) = initializers.get(class) {
                            queue.push_back((*initializer, feature));
                        }
                    }
                }
            }
            for object in self.objects.get(method).into_iter().flatten() {
                // Registering the settings callback does not execute its body.
                if feature == "discover" && self.settings.contains(object) {
                    continue;
                }
                for callee in callbacks.get(object.as_str()).into_iter().flatten() {
                    queue.push_back((*callee, feature));
                }
            }
        }
        labels
    }
}

impl Sites {
    pub(super) fn features(&self, labels: &HashMap<Method, Labels>) -> Labels {
        self.callers
            .iter()
            .filter_map(|method| labels.get(method))
            .flatten()
            .copied()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Reference;
    use super::*;

    #[test]
    fn propagates_all_callers_across_dexes_and_cycles_but_not_unrelated_names() {
        let mut graph = Graph::default();
        graph
            .parents
            .insert("LP;".into(), "Lcom/lagradost/cloudstream3/MainAPI;".into());
        let search =
            "LP;->search(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let details =
            "LP;->load(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let unrelated = "LParser;->search(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let home = "LP;->getMainPage()Ljava/util/List;";
        let shared = "LHelper;->doWork()V";
        let inner = "LHelper;->inner()V";
        graph
            .methods
            .extend([search, details, unrelated, home, shared, inner].map(Arc::from));
        let mut sites = HashMap::new();
        for (dex, target, callers) in [
            (0, shared, vec![details, search, inner, home]),
            (1, inner, vec![shared]),
        ] {
            let key = (dex, Reference::Method(1));
            graph.targets.insert(key, target.into());
            sites.insert(
                key,
                Sites {
                    callers: callers.into_iter().map(Arc::from).collect(),
                    ..Default::default()
                },
            );
        }
        let labels = graph.trace(&sites);
        assert_eq!(
            labels[inner],
            BTreeSet::from(["home", "search", "playback"])
        );
        assert!(!labels.contains_key(unrelated));
    }

    #[test]
    fn static_use_reaches_initializer_and_parent_but_not_unrelated_callbacks() {
        let mut graph = Graph::default();
        graph
            .parents
            .insert("LP;".into(), "Lcom/lagradost/cloudstream3/MainAPI;".into());
        graph.parents.insert("LChild;".into(), "LBase;".into());
        let home = "LP;->getMainPage()Ljava/util/List;";
        let child = "LChild;-><clinit>()V";
        let parent = "LBase;-><clinit>()V";
        let unrelated = "LChild;->run()V";
        graph
            .methods
            .extend([home, child, parent, unrelated].map(Arc::from));
        graph
            .initializes
            .entry(home.into())
            .or_default()
            .insert("LChild;".into());
        let labels = graph.trace(&HashMap::new());
        assert_eq!(labels.get(child), Some(&BTreeSet::from(["home"])));
        assert_eq!(labels.get(parent), Some(&BTreeSet::from(["home"])));
        assert!(!labels.contains_key(unrelated));
    }

    #[test]
    fn registering_a_settings_lambda_does_not_execute_its_dialog_during_discovery() {
        let mut graph = Graph::default();
        graph.parents.insert(
            "LP;".into(),
            "Lcom/lagradost/cloudstream3/plugins/Plugin;".into(),
        );
        let load = "LP;->load(Landroid/content/Context;)V";
        let callback = "LCallback;->invoke(Ljava/lang/Object;)Ljava/lang/Object;";
        let dialog = "LDialog;->onCreateView()V";
        graph
            .methods
            .extend([load, callback, dialog].map(Arc::from));
        graph.settings.insert("LCallback;".into());
        graph
            .objects
            .entry(load.into())
            .or_default()
            .insert("LCallback;".into());
        graph
            .objects
            .entry(callback.into())
            .or_default()
            .insert("LDialog;".into());
        let labels = graph.trace(&HashMap::new());
        assert_eq!(labels[load], BTreeSet::from(["discover"]));
        assert_eq!(labels[dialog], BTreeSet::from(["settings"]));
    }
}
