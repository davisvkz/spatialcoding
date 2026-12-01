use spatialcoding::app::SpatialCodingApp;
use spatialcoding::cli::{self, Command, USAGE};
use spatialcoding::telemetry::{self, Mode};

// The dependency analysis parses every open file on all cores; the default
// allocator serializes those threads (TASK-83).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> eframe::Result {
    let command = cli::parse(std::env::args().skip(1));
    if let Ok(Command::Help) = command {
        println!("{USAGE}");
        return Ok(());
    }
    let mode = if matches!(command, Ok(Command::Mcp)) { Mode::Mcp } else { Mode::App };
    // Held to the end of `main`: dropping it flushes the log file. An early
    // exit goes through `Guard::exit` for the same reason.
    let log = telemetry::init(mode);

    let startup = match command {
        Ok(Command::Help) => unreachable!("answered above"),
        Ok(Command::Mcp) => return run_mcp(log),
        Ok(Command::Run(opts)) => opts.resolve(),
        Err(e) => Err(e),
    };
    let startup = match startup {
        Ok(startup) => startup,
        Err(e) => {
            tracing::error!(error = %e, "bad command line");
            eprintln!("error: {e}\n\n{USAGE}");
            log.exit(2);
        }
    };
    tracing::info!(dir = ?startup.dir, files = startup.open.len(), open_all = startup.open_all, layout = startup.layout, "starting");
    // A frame over the threshold is logged with the time of its parts.
    telemetry::FrameWatch::enable();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 600.0])
            .with_title("SpatialCoding"),
        ..Default::default()
    };

    eframe::run_native(
        "SpatialCoding",
        options,
        Box::new(move |cc| {
            telemetry::log_environment(cc);
            let mut app = SpatialCodingApp::new(cc);
            if let Some(path) = spatialcoding::settings_store::default_path() {
                app.enable_settings_persistence(path);
            }
            app.enable_bridge();
            app.apply_startup(&startup);
            Ok(Box::new(app))
        }),
    )
}

/// `--mcp`: speak MCP on stdio and forward every tool call to the running app.
#[cfg(unix)]
fn run_mcp(log: telemetry::Guard) -> eframe::Result {
    use spatialcoding::server::{bridge, mcp};
    let mut backend = mcp::AppBackend::new(bridge::socket_dir());
    let stdin = std::io::stdin().lock();
    if let Err(e) = mcp::serve(stdin, std::io::stdout().lock(), &mut backend) {
        tracing::error!(error = %e, "MCP relay stopped");
        eprintln!("error: {e}");
        log.exit(1);
    }
    Ok(())
}

#[cfg(not(unix))]
fn run_mcp(log: telemetry::Guard) -> eframe::Result {
    tracing::error!("--mcp is not available on this platform");
    eprintln!("error: --mcp needs a Unix socket and is not available on this platform");
    log.exit(2);
}
