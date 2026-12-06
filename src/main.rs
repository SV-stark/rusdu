use rusdu::{cli, config, export, scan, ui};

use anyhow::Result;
use std::io::IsTerminal;
use std::path::PathBuf;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn format_io_error(err: &std::io::Error) -> String {
    let msg = err.to_string();
    if let Some(idx) = msg.rfind(" (os error ") {
        msg[..idx].to_string()
    } else {
        msg
    }
}

fn main() -> Result<()> {
    let mut args = match cli::Args::parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    // Load configuration files unless ignored
    if !args.ignore_config {
        if let Err(e) = config::load_config(&mut args) {
            eprintln!("Warning: failed to load configuration: {}", e);
        }
    }

    // Initialize logging
    if let Some(ref log_path) = args.log_file {
        match std::fs::File::create(log_path) {
            Ok(file) => {
                let mut builder = env_logger::Builder::new();
                builder.target(env_logger::Target::Pipe(Box::new(file)));
                builder.filter_level(log::LevelFilter::Info);
                builder.init();
            }
            Err(e) => {
                eprintln!("Warning: failed to create log file {:?}: {}", log_path, e);
                env_logger::init();
            }
        }
    } else {
        env_logger::init();
    }

    if let Some(ref exclude_path) = args.exclude_from {
        if let Err(e) = std::fs::File::open(exclude_path) {
            eprintln!(
                "Error reading excludes from {}: {}.",
                exclude_path.display(),
                format_io_error(&e)
            );
            std::process::exit(1);
        }
    }

    if let Some(ref export_path) = args.export_json.as_ref().or(args.export_bin.as_ref()) {
        if *export_path != std::path::Path::new("-") {
            if let Err(e) = std::fs::File::create(export_path) {
                eprintln!("Error opening export file: {}.", format_io_error(&e));
                std::process::exit(1);
            }
        }
    }

    if args.import_file.is_none()
        && args.export_json.is_none()
        && args.export_bin.is_none()
        && !std::io::stdin().is_terminal()
    {
        eprintln!("Standard input is not a TTY. Did you mean to import a file using '-f -'?");
        std::process::exit(1);
    }

    // Determine target directory / path
    let scan_path = args.path.clone().unwrap_or_else(|| PathBuf::from("."));

    // If an import file was specified
    let arena = if let Some(ref import_path) = args.import_file {
        if !args.silent && std::io::stderr().is_terminal() {
            if import_path == std::path::Path::new("-") {
                eprintln!("Importing from stdin...");
            } else {
                eprintln!("Importing from {}...", import_path.display());
            }
        }
        match export::import_file(import_path) {
            Ok(arena) => arena,
            Err(e) => {
                if let Some(io_err) = e.downcast_ref::<std::io::Error>() {
                    eprintln!(
                        "Error reading file '{}': {}.",
                        import_path.display(),
                        format_io_error(io_err)
                    );
                    std::process::exit(1);
                }
                return Err(e);
            }
        }
    } else {
        // Otherwise scan the directory
        let progress_mode = if args.silent {
            scan::ProgressMode::Silent
        } else if args.line_progress {
            scan::ProgressMode::Line
        } else if args.fullscreen_progress {
            scan::ProgressMode::Fullscreen
        } else if args.export_json.is_some() || args.export_bin.is_some() {
            let is_stdout = args
                .export_json
                .as_ref()
                .is_some_and(|p| p == std::path::Path::new("-"))
                || args
                    .export_bin
                    .as_ref()
                    .is_some_and(|p| p == std::path::Path::new("-"));
            if is_stdout || !std::io::stderr().is_terminal() {
                scan::ProgressMode::Silent
            } else {
                scan::ProgressMode::Line
            }
        } else {
            scan::ProgressMode::Fullscreen
        };

        let scan_opts = scan::ScanOptions::from_args(&args);
        scan::scan_directory(&scan_path, scan_opts, progress_mode)?
    };

    // If exporting, perform export and exit
    if let Some(ref export_json_path) = args.export_json {
        let compress = args.compress;
        let compress_level = args.compress_level.unwrap_or(scan::DEFAULT_COMPRESS_LEVEL);
        export::export_json(&arena, export_json_path, compress, compress_level)?;
        return Ok(());
    }

    if let Some(ref export_bin_path) = args.export_bin {
        let block_size = args
            .export_block_size
            .unwrap_or(scan::DEFAULT_BLOCK_SIZE_KB);
        let compress_level = args.compress_level.unwrap_or(scan::DEFAULT_COMPRESS_LEVEL);
        export::export_bin(&arena, export_bin_path, block_size, compress_level)?;
        return Ok(());
    }

    // Start interactive TUI browser
    if args.import_file.as_deref() != Some(std::path::Path::new("-"))
        && !std::io::stdin().is_terminal()
    {
        eprintln!("Standard input is not a TTY. Did you mean to import a file using '-f -'?");
        std::process::exit(1);
    }
    ui::run_tui(arena, args)?;

    Ok(())
}
