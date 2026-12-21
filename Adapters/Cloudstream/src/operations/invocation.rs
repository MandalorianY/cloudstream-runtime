//! Apply the requested host policy and execute one operation on a fresh VM.
mod session;
use crate::operation::Operation;
use crate::{playback, runtime_providers::DetailsMode, Runtime};
use session::Session;

use extension_runtime_core::{status::Status, AdapterFailure, HostCapabilities, PreparedProgram};
use serde_json::Value;

pub(super) struct Invocation<'a> {
    class: &'a str,
    provider: usize,
    provider_identity: Option<&'a str>,
    timeout: Option<std::time::Duration>,
    inputs: Inputs<'a>,
    settings: Value,
}

#[derive(Clone, Copy)]
enum Inputs<'a> {
    Discover,
    Describe,
    Sources,
    Home(i32),
    Search(&'a str, i32),
    Details(&'a str, DetailsMode),
    Streams(&'a str),
    Preferences,
}

impl<'a> Invocation<'a> {
    pub(super) fn parse(operation: Operation, request: &'a Value) -> Result<Self, AdapterFailure> {
        let invalid = |message| AdapterFailure::new(Status::InvalidRequest, message);
        let class = request["pluginClass"]
            .as_str()
            .ok_or_else(|| invalid("missing plugin class"))?;
        let provider = match request.get("provider") {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .ok_or_else(|| invalid("invalid provider"))?,
        };
        let timeout = request
            .get("executionTimeoutMillis")
            .map(|budget| {
                budget
                    .as_u64()
                    .filter(|value| (1000..=180_000).contains(value))
                    .map(std::time::Duration::from_millis)
                    .ok_or_else(|| invalid("invalid execution timeout"))
            })
            .transpose()?;
        let query = |message| request["query"].as_str().ok_or_else(|| invalid(message));
        let page = request["page"].as_i64().and_then(|n| i32::try_from(n).ok());
        let inputs = match operation {
            Operation::Discover => Inputs::Discover,
            Operation::Describe => Inputs::Describe,
            Operation::Sources => Inputs::Sources,
            Operation::Home => Inputs::Home(page.ok_or_else(|| invalid("invalid page"))?),
            Operation::Search => Inputs::Search(
                query("missing query")?,
                page.ok_or_else(|| invalid("invalid page"))?,
            ),
            Operation::Details => {
                let mode = if request["reportDetails"] == true {
                    DetailsMode::Report {
                        preferred_season: request["preferredSeason"]
                            .as_u64()
                            .and_then(|season| i32::try_from(season).ok()),
                    }
                } else {
                    DetailsMode::Full
                };
                Inputs::Details(query("missing content URL")?, mode)
            }
            Operation::SeasonDetails => Inputs::Details(
                query("missing content URL")?,
                DetailsMode::Season(
                    page.filter(|value| *value >= -2)
                        .ok_or_else(|| invalid("invalid season"))?,
                ),
            ),
            Operation::Streams => Inputs::Streams(query("missing playback data")?),
            Operation::Preferences => Inputs::Preferences,
        };
        let provider_identity = request
            .get("providerIdentity")
            .map(|value| {
                if matches!(
                    inputs,
                    Inputs::Discover | Inputs::Describe | Inputs::Preferences
                ) {
                    return Err(invalid("unexpected provider identity"));
                }
                value
                    .as_str()
                    .filter(|identity| !identity.is_empty())
                    .ok_or_else(|| invalid("invalid provider identity"))
            })
            .transpose()?;
        let settings = match (inputs, &request["query"]) {
            (Inputs::Preferences, Value::String(query)) => {
                serde_json::from_str(query).map_err(|_| invalid("invalid settings request"))?
            }
            (Inputs::Preferences, value) if !value.is_null() => {
                return Err(invalid("invalid settings request"));
            }
            _ => Value::Null,
        };
        Ok(Self {
            class,
            provider,
            provider_identity,
            timeout,
            inputs,
            settings,
        })
    }
}

impl Runtime {
    pub fn discover_providers(&mut self) -> Result<Value, String> {
        let rows = self.guest().provider_descriptors()?;
        let mut providers = Vec::with_capacity(rows.len());
        for (index, (registration, mut provider)) in rows.into_iter().enumerate() {
            // Keep registration order: the host uses this index for later operations.
            // Any source-discovery failure rejects the entire activation.
            provider["sources"] =
                self.extension_sources_with_registration(index, Some(&registration))?;
            providers.push(provider);
        }
        Ok(Value::Array(providers))
    }
}

pub(super) fn execute_operation(
    program: &PreparedProgram,
    invocation: &Invocation<'_>,
    request: &Value,
    host: &HostCapabilities,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<std::time::Instant>,
) -> Result<Value, AdapterFailure> {
    let mut session = Session::open(program, invocation, request, host, stop, deadline)?;
    let cancel_http = || host.cancel_transport();
    match invocation.inputs {
        Inputs::Discover => session.discover(),
        Inputs::Describe => session.catalog(|guest, _| guest.descriptors()),
        Inputs::Sources => session.confirm_sources(&request["sourceOverrides"]),
        Inputs::Home(page) => session.catalog(|guest, provider| {
            guest.home_with_transport(
                provider,
                page,
                host.http.clone(),
                request["reportHome"] == true,
                cancel_http,
            )
        }),
        Inputs::Streams(data) => match playback::plan(request, host, || session.sources())? {
            playback::Plan::Race(race) => {
                let deadline = session.into_deadline();
                race.resolve(
                    request,
                    |job, stop| execute_operation(program, invocation, &job, host, stop, deadline),
                    cancel_http,
                )
            }
            playback::Plan::Guest(lookup) => session.streams(lookup, data, cancel_http),
        },
        Inputs::Details(url, mode) => session.catalog(|guest, provider| {
            guest.details_with_transport(provider, url, host.http.clone(), mode, cancel_http)
        }),
        Inputs::Search(query, page) => session.catalog(|guest, provider| {
            guest.search_with_transport(provider, query, page, host.http.clone(), cancel_http)
        }),
        Inputs::Preferences => session.preferences(&invocation.settings, host),
    }
}
