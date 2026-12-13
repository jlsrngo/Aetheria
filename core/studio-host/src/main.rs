use ::studio_host::{desktop, init_engine_and_bind, mcp, run_axum_server, ENGINE_VERSION};
use std::time::Duration;

#[cfg(windows)]
fn attach_console_if_present() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    unsafe {
        let _ = AttachConsole(0xFFFFFFFF);
    }
}

#[cfg(not(windows))]
fn attach_console_if_present() {}

fn main() {
    attach_console_if_present();

    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let is_engine = exe_name.contains("engine");

    let args: Vec<String> = std::env::args().collect();
    let mut port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4196);
    let mut hostname = String::from("127.0.0.1");
    // Engine binary defaults to headless/server mode (never opens WebView2 GUI)
    let mut headless = is_engine;
    let mut mcp_stdio = false;
    let mut mcp_workspace: Option<String> = None;
    let mut mcp_scope = mcp::McpScope::StudioAuthor;
    // K-WF15: collected Blender-style render flags for batch mode.
    let mut batch_raw: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mcp" => {
                mcp_stdio = true;
                i += 1;
            }
            "--workspace" if i + 1 < args.len() => {
                mcp_workspace = Some(args[i + 1].clone());
                i += 2;
            }
            "--scope" if i + 1 < args.len() => {
                mcp_scope = mcp::McpScope::from_str_lossy(&args[i + 1]);
                i += 2;
            }
            "serve" | "--headless" | "--server" => {
                headless = true;
                i += 1;
            }
            "gui" | "--gui" | "--ui" => {
                headless = false;
                i += 1;
            }
            "--port" | "-p" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    port = p;
                }
                i += 2;
            }
            "--hostname" | "-h" if i + 1 < args.len() => {
                hostname = args[i + 1].clone();
                i += 2;
            }
            "--version" | "-v" => {
                println!("aetheria-engine {}", ENGINE_VERSION);
                return;
            }
            "-b" | "--background" => {
                headless = true;
                batch_raw.push(args[i].clone());
                i += 1;
            }
            "-a" | "--render-anim" | "-x" | "--use-extension" | "--no-overwrite" | "--placeholders"
            | "--disable-liboverride-auto-resync" => {
                batch_raw.push(args[i].clone());
                i += 1;
            }
            "-S" | "--scene" | "-s" | "--frame-start" | "-e" | "--frame-end" | "-j"
            | "--frame-jump" | "-f" | "--render-frame" | "-o" | "--render-output" | "-E"
            | "--engine" | "-F" | "--render-format" | "-t" | "--threads" if i + 1 < args.len() => {
                batch_raw.push(args[i].clone());
                batch_raw.push(args[i + 1].clone());
                i += 2;
            }
            other if other.contains('=') && other.starts_with('-') => {
                const RENDER_EQ_FLAGS: [&str; 10] = [
                    "--scene",
                    "--frame-start",
                    "--frame-end",
                    "--frame-jump",
                    "--render-frame",
                    "--render-output",
                    "--engine",
                    "--render-format",
                    "--threads",
                    "--background",
                ];
                let flag = other.split('=').next().unwrap_or("");
                if RENDER_EQ_FLAGS.contains(&flag) || flag == "-b" {
                    if flag == "--background" {
                        headless = true;
                    }
                    batch_raw.push(args[i].clone());
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    // K-WF15: validate/print the headless batch plan (JSONL) before
    // serving; frame rendering itself runs through the HTTP render
    // APIs / scene-core sequence job in this process.
    if !batch_raw.is_empty() {
        match scene_core::cli_render::parse_render_cli(&batch_raw) {
            Ok(plan) => {
                println!("{}", plan.to_jsonl_plan());
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
    }

    if mcp_stdio {
        mcp::run_mcp_stdio_bridge(mcp_workspace, mcp_scope);
        return;
    }

    if headless || std::env::var("AETHERIA_HEADLESS").as_deref() == Ok("1") {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime");
        rt.block_on(async move {
            println!("================================================================");
            println!(
                "       AETHERIA ENGINE - Native AI & Daemon Server (v{})         ",
                ENGINE_VERSION
            );
            println!("================================================================");
            let (listener, _url, actual_port) = init_engine_and_bind(&hostname, port).await;
            println!(
                " [Engine]  Axum API Engine listening on http://{}:{}",
                hostname, actual_port
            );
            println!(" [Bridge]  Local-CLI Bridge on http://127.0.0.1:20288/v1");
            println!(" [Status]  Headless Engine Daemon Active (No Web UI Window)");
            println!("----------------------------------------------------------------");
            println!(" Live AI Activity & Telemetry Logs (Press Ctrl+C to stop):");
            println!("================================================================");
            use std::io::Write;
            let _ = std::io::stdout().flush();
            run_axum_server(listener, actual_port).await;
        });
    } else {
        // Standalone Desktop GUI Mode
        if std::env::var("AETHERIA_HIDE_CONSOLE").as_deref() == Ok("1") {
            desktop::hide_console_window();
        } else {
            println!("================================================================");
            println!(
                "          AETHERIA - AI Animation Production Engine (v{})           ",
                ENGINE_VERSION
            );
            println!("================================================================");
            println!(
                " [Engine]  Axum Engine running on http://{}:{}",
                hostname, port
            );
            println!(" [Bridge]  Local-CLI Bridge on http://127.0.0.1:20288/v1");
            println!(" [UI Mode] Native Windows WebView2 Desktop Active");
            println!("----------------------------------------------------------------");
            println!(" Live AI Activity & Telemetry Logs:");
            println!("================================================================");
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<String>();
        let host_clone = hostname.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("Failed to create background Tokio runtime");
            rt.block_on(async move {
                // Check if another aetheria-engine is already listening on `port`
                let probe_url = format!("http://{}:{}/api/health", host_clone, port);
                let already_up = reqwest::Client::builder()
                    .timeout(Duration::from_millis(400))
                    .build()
                    .unwrap()
                    .get(&probe_url)
                    .send()
                    .await
                    .map(|r| r.status().is_success())
                    .unwrap_or(false);

                if already_up {
                    let existing_url = format!("http://{}:{}", host_clone, port);
                    let _ = ready_tx.send(existing_url);
                    loop {
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                    }
                } else {
                    let (listener, url, actual_port) =
                        init_engine_and_bind(&host_clone, port).await;
                    let _ = ready_tx.send(url);
                    run_axum_server(listener, actual_port).await;
                }
            });
        });

        let app_url = ready_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| format!("http://{}:{}", hostname, port));
        desktop::launch_desktop_window(&app_url);
    }
}
