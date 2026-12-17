use probe_compatibility::{episodes, first_episode};
use serde_json::Value;
use std::collections::BTreeSet;

mod probe_compatibility;
mod tool_sdk;

struct BrowserProbeChild(std::process::Child);
impl Drop for BrowserProbeChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args
        .first()
        .is_some_and(|argument| argument == "--stdlib-native-classes")
    {
        return print_stdlib_native_classes();
    }
    if let Some(mode @ ("--compatibility-offline" | "--compatibility-observations")) =
        args.first().map(String::as_str)
    {
        return probe_compatibility::run(&args[1..], None, mode == "--compatibility-observations");
    }
    if args
        .first()
        .is_some_and(|argument| argument == "--compatibility-headless")
    {
        let [_, python, worker, ..] = args.as_slice() else {
            return Err("missing desktop HTTP transport".into());
        };
        return probe_compatibility::run(&args[3..], Some((python, worker)), false);
    }
    if args.len() < 2 {
        return Err("Usage: runtime-probe PACKAGE SDK.dex [LIBRARY.dex ...]".into());
    }
    let package = std::fs::read(&args[0])?;
    let sdk = std::fs::read(&args[1])?;
    let extra = args
        .iter()
        .skip(2)
        .map(std::fs::read)
        .collect::<Result<Vec<_>, _>>()?;
    let mut libraries = vec![sdk.as_slice()];
    libraries.extend(extra.iter().map(Vec::as_slice));
    let plugin_class = std::env::var("CLOUDSTREAM_PROBE_PLUGIN_CLASS")
        .map_err(|_| "Set CLOUDSTREAM_PROBE_PLUGIN_CLASS to the package plugin descriptor")?;
    if std::env::var("CLOUDSTREAM_PROBE_SETTINGS").is_ok() {
        // Settings need the same platform facade installed before plugin load
        // as native host invocations; the legacy direct VM path omits it.
        let mut request =
            serde_json::json!({"operation":"preferences", "pluginClass":plugin_class});
        request["diagnostics"] = Value::Bool(std::env::var("CLOUDSTREAM_PROBE_LOG").is_ok());
        if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_PREFERENCES") {
            request["preferences"] = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        }
        if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_SETTINGS_REQUEST") {
            request["query"] = Value::String(std::fs::read_to_string(path)?);
        }
        let storage = probe_compatibility::ProbeStorage::new()?;
        let host = extension_runtime_core::HostCapabilities {
            private_files: Some(storage.private_files()),
            ..Default::default()
        };
        let settings =
            cloudstream_adapter::operations::execute(&package, &libraries, &request, &host)?;
        if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
            std::fs::write(path, settings.to_string())?;
        }
        // Preference values belong only in the explicitly requested output file.
        let value = &settings["value"];
        let definitions = value["settings"].as_array().map_or(0, Vec::len);
        let interface = value["interface"].is_object();
        eprintln!("Settings: {definitions} definitions; custom interface: {interface}");
        return Ok(());
    }
    let mut runtime = cloudstream_runtime::Runtime::prepare(&package, &libraries)?;
    if std::env::var("CLOUDSTREAM_PROBE_LOG").is_ok() {
        runtime.enable_diagnostics()?;
    }
    // Opt-in native renderer fixture; production uses the signed host capability broker.
    if let Ok(executable) = std::env::var("CLOUDSTREAM_PROBE_BROWSER_HELPER") {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::process::{Command, Stdio};
        let mut child = Command::new(executable)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().ok_or("browser input unavailable")?;
        let mut output = BufReader::new(child.stdout.take().ok_or("browser output unavailable")?);
        let child = BrowserProbeChild(child);
        let exchange = std::cell::RefCell::new(
            move |request: &serde_json::Value| -> Result<serde_json::Value, String> {
                let _keep_child_alive = &child;
                writeln!(input, "{}", request)
                    .and_then(|_| input.flush())
                    .map_err(|_| "browser write failed")?;
                let mut reply = String::new();
                (&mut output)
                    .take(1024 * 1024 + 1)
                    .read_line(&mut reply)
                    .map_err(|_| "browser read failed")?;
                if reply.len() > 1024 * 1024 {
                    return Err("browser response limit".into());
                }
                serde_json::from_str(&reply).map_err(|_| "invalid browser reply".into())
            },
        );
        runtime.set_browser(move |request| exchange.borrow_mut()(request));
        // Dropping the VM callback terminates and reaps the native renderer helper.
        // The caller bounds the entire probe, including a stalled helper read.
    }
    let captures = std::env::var("CLOUDSTREAM_PROBE_HTTP_DIR")
        .ok()
        .map(std::path::PathBuf::from);
    if let Some(directory) = &captures {
        std::fs::create_dir_all(directory)?;
    }
    let request_index = std::sync::atomic::AtomicUsize::new(0);
    let transport: dexvm::vm::scheduler::Transport = std::sync::Arc::new(move |request| {
        use dexvm::vm::native::http::HttpResp;
        use std::process::Command;
        if request.proxy.is_some() {
            return HttpResp {
                code: 599,
                message: "proxy route requires platform broker".into(),
                headers: vec![],
                body: None,
                media_prefix: None,
                redirect: None,
            };
        }
        let index = request_index.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let base =
            std::env::temp_dir().join(format!("cloudstream-probe-{}-{index}", std::process::id()));
        let body = base.with_extension("body");
        let headers = base.with_extension("headers");
        let mut command = Command::new("/usr/bin/curl");
        command.args([
            "--silent",
            "--globoff",
            "--compressed",
            "--max-redirs",
            "5",
            "--max-time",
            "20",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--write-out",
            "%{http_code}",
            "--request",
            &request.method,
        ]);
        command
            .arg("--dump-header")
            .arg(&headers)
            .arg("--output")
            .arg(&body);
        if request.follow_redirects != Some(false) {
            command.arg("--location");
        }
        if request.method == "HEAD" {
            command.arg("--head");
        } else {
            command.args(["--max-filesize", "8388608"]);
        }
        if let Some(milliseconds) = request.connect_timeout_ms {
            command.args([
                "--connect-timeout",
                &(f64::from(milliseconds) / 1000.0).min(20.0).to_string(),
            ]);
        }
        if let Some(milliseconds) = request.read_timeout_ms {
            command.args([
                "--max-time",
                &(f64::from(milliseconds) / 1000.0).min(20.0).to_string(),
            ]);
        }
        for (k, v) in &request.headers {
            command.arg("--header").arg(format!("{k}: {v}"));
        }
        if request.body.is_some() {
            command.args(["--data-binary", "@-"]);
        }
        command.arg(request.url.replace('|', "%7C"));
        if std::env::var("CLOUDSTREAM_PROBE_HOME").is_ok() {
            let path = request.url.split('?').next().unwrap_or("");
            let query = request.url.split_once('?').map(|(_, q)| q).unwrap_or("");
            eprintln!(
                "Home request path={} keys={:?} page={:?}",
                path,
                query
                    .split('&')
                    .map(|p| p.split('=').next().unwrap_or(""))
                    .collect::<Vec<_>>(),
                query.split('&').find(|p| p.starts_with("page="))
            );
        }
        let result = if let Some(bytes) = &request.body {
            use std::{io::Write, process::Stdio};
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .and_then(|mut child| {
                    let wrote = child
                        .stdin
                        .take()
                        .expect("curl stdin was piped")
                        .write_all(bytes);
                    let output = child.wait_with_output()?;
                    wrote.map(|()| output)
                })
        } else {
            command.output()
        };
        let code = result
            .as_ref()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8_lossy(&o.stdout).parse().ok())
            .unwrap_or(599);
        let response_headers = std::fs::read_to_string(&headers)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                line.split_once(':')
                    .map(|(k, v)| (k.to_string(), v.trim().to_string()))
            })
            .collect();
        let response_body = if request.method == "HEAD" {
            None
        } else {
            std::fs::read(&body).ok()
        };
        if let Some(directory) = &captures {
            let metadata = serde_json::json!({"url":request.url,"method":request.method,"headers":request.headers,"body":request.body,"status":code});
            let _ = std::fs::write(
                directory.join(format!("{index}.json")),
                metadata.to_string(),
            );
            if let Some(bytes) = &response_body {
                let _ = std::fs::write(directory.join(format!("{index}.body")), bytes);
            }
        }
        if code >= 400 && std::env::var("CLOUDSTREAM_PROBE_HOME").is_ok() {
            if let Some(v) = response_body
                .as_ref()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
            {
                eprintln!(
                    "Home API status_code={:?} message={:?}",
                    v["status_code"].as_i64(),
                    v["status_message"]
                        .as_str()
                        .filter(|s| s.len() < 160 && !s.contains("http") && !s.contains("api_key"))
                );
            }
        }
        eprintln!(
            "HTTP status={code} bytes={} prefix={:02x?}",
            response_body.as_ref().map(Vec::len).unwrap_or(0),
            response_body
                .as_ref()
                .map(|b| &b[..b.len().min(4)])
                .unwrap_or(&[])
        );
        let _ = std::fs::remove_file(body);
        let _ = std::fs::remove_file(headers);
        HttpResp {
            media_prefix: None,
            redirect: None,
            code,
            message: "Host response".into(),
            headers: response_headers,
            body: response_body,
        }
    });
    let immediate_http = transport.clone();
    runtime.set_http(move |request| immediate_http(request));
    if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_PREFERENCES") {
        runtime.seed_plugin_preferences(&serde_json::from_str(&std::fs::read_to_string(path)?)?)?;
    }
    let initialized = runtime.initialize_plugin(&plugin_class);
    save_diagnostics(&mut runtime)?;
    initialized?;
    eprintln!("{}", runtime.descriptors()?);
    let provider = std::env::var("CLOUDSTREAM_PROBE_PROVIDER")
        .ok()
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    if let Ok(name) = std::env::var("CLOUDSTREAM_PROBE_SOURCE") {
        let mut sources = runtime.extension_sources(provider)?;
        let sources = sources.as_array_mut().ok_or("source schema missing")?;
        if !sources.iter().any(|source| source["name"] == name) {
            return Err("source unavailable".into());
        }
        for source in sources.iter_mut() {
            source["isEnabled"] = serde_json::json!(source["name"] == name);
        }
        runtime.configure_extension_sources(provider, &serde_json::json!(sources))?;
    }
    if std::env::var("CLOUDSTREAM_PROBE_DESCRIBE").is_ok() {
        return Ok(());
    }
    if std::env::var("CLOUDSTREAM_PROBE_SOURCES").is_ok() {
        let sources = runtime.extension_sources(provider)?;
        if let Ok(output) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
            std::fs::write(output, sources.to_string())?;
        }
        eprintln!("Sources: {}", sources.as_array().map(Vec::len).unwrap_or(0));
        return Ok(());
    }
    if std::env::var("CLOUDSTREAM_PROBE_HOME").is_ok() {
        let home = runtime.home(provider, 1);
        save_diagnostics(&mut runtime)?;
        let home = home?;
        if let Ok(output) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
            std::fs::write(output, home.to_string())?;
        }
        eprintln!(
            "Home: {} shelves",
            home["shelves"].as_array().map(Vec::len).unwrap_or(0)
        );
        return Ok(());
    }
    if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_DATA") {
        let data = std::fs::read_to_string(path)?;
        let result = if let Ok(referer) = std::env::var("CLOUDSTREAM_PROBE_EXTRACT_REFERER") {
            runtime.extract(data.trim(), &referer)
        } else {
            runtime.streams(provider, &data, transport.clone())
        };
        if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_LOG") {
            std::fs::write(path, runtime.diagnostics()?.join("\n"))?;
        }
        let result = result?;
        require_playable_links(&result)?;
        if let Ok(output) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
            std::fs::write(output, result.to_string())?;
        }
        eprintln!(
            "Streams: links={} subtitles={}",
            result["links"].as_array().map(Vec::len).unwrap_or(0),
            result["subtitles"].as_array().map(Vec::len).unwrap_or(0)
        );
        return Ok(());
    }
    let queries = std::env::var("CLOUDSTREAM_PROBE_QUERY")
        .map(|query| vec![query])
        .unwrap_or_else(|_| vec!["simpson".into(), "razmoket".into()]);
    for query in &queries {
        let result = runtime.search(provider, query, 1);
        save_diagnostics(&mut runtime)?;
        let result = result?;
        let items = result["items"].as_array().ok_or("missing search items")?;
        eprintln!(
            "{query}: {:?}",
            items
                .iter()
                .filter_map(|i| i["name"].as_str())
                .collect::<Vec<_>>()
        );
        if std::env::var("CLOUDSTREAM_PROBE_DETAILS").is_ok()
            || std::env::var("CLOUDSTREAM_PROBE_STREAMS").is_ok()
        {
            let show = items
                .iter()
                .find(|i| {
                    i["name"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case(query))
                })
                .or_else(|| {
                    items.iter().find(|i| {
                        i["name"]
                            .as_str()
                            .is_some_and(|s| s.to_lowercase().contains(&query.to_lowercase()))
                    })
                })
                .or_else(|| items.first())
                .ok_or("content missing")?;
            let details_url = show["url"].as_str().ok_or("content URL missing")?;
            let details = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runtime.details(provider, details_url)
            }))
            .unwrap_or_else(|_| Err("guest heap limit or unsupported bytecode".into()));
            eprintln!("Heap: {:?}", runtime.heap_summary());
            save_diagnostics(&mut runtime)?;
            let details = details?;
            eprintln!(
                "Details: {} · {} episodes",
                details["name"],
                episodes(&details).count()
            );
            if std::env::var("CLOUDSTREAM_PROBE_STREAMS").is_ok() {
                let payload = match first_episode(episodes(&details), None) {
                    Some(episode) => episode["data"].as_str(),
                    None => details["dataUrl"].as_str(),
                }
                .ok_or("playback data missing")?;
                std::fs::write(
                    std::env::temp_dir().join(format!("cloudstream-{query}-episode.txt")),
                    payload,
                )?;
                let result = runtime.streams(provider, payload, transport.clone());
                save_diagnostics(&mut runtime)?;
                let result = result?;
                require_playable_links(&result)?;
                if let Ok(output) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
                    std::fs::write(output, result.to_string())?;
                }
                eprintln!(
                    "Streams: links={} subtitles={} sources={:?}",
                    result["links"].as_array().map(Vec::len).unwrap_or(0),
                    result["subtitles"].as_array().map(Vec::len).unwrap_or(0),
                    result["links"].as_array().map(|v| v
                        .iter()
                        .filter_map(|i| i["name"].as_str())
                        .collect::<Vec<_>>())
                );
            } else if let Ok(output) = std::env::var("CLOUDSTREAM_PROBE_OUTPUT") {
                std::fs::write(output, details.to_string())?;
            }
        }
    }

    Ok(())
}

fn print_stdlib_native_classes() -> Result<(), Box<dyn std::error::Error>> {
    let mut vm = dexvm::vm::Vm::new(Vec::new(), Box::new(std::io::sink()))?;
    vm.register_natives();
    let mut classes: BTreeSet<_> = dexvm::vm::class::SHIM_CLASSES
        .iter()
        .map(|shim| shim.desc)
        .collect();
    classes.extend(vm.natives.keys().map(|&(class, _, _)| vm.str_of(class)));
    for class in classes
        .into_iter()
        .filter(|class| class.starts_with("Lkotlin/"))
    {
        println!("{}.class", &class[1..class.len() - 1]);
    }
    Ok(())
}

fn save_diagnostics(
    runtime: &mut cloudstream_runtime::Runtime,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(path) = std::env::var("CLOUDSTREAM_PROBE_LOG") {
        std::fs::write(path, runtime.diagnostics()?.join("\n"))?;
    }
    Ok(())
}

fn require_playable_links(result: &serde_json::Value) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("CLOUDSTREAM_PROBE_REQUIRE_LINKS").as_deref() == Ok("1")
        && !result["links"]
            .as_array()
            .is_some_and(|links| !links.is_empty())
    {
        return Err("no playable links resolved".into());
    }
    Ok(())
}
