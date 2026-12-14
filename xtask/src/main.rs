mod licenses;
mod package;

use anyhow::{Context, Result, bail};
use flate2 as _; // Select the pure-Rust compression backend used by zip.
use std::{env, path::PathBuf, process::Command};

fn main() {
    if let Err(error) = run() {
        eprintln!("Error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("dist") => {
            let mut options = package::Options::default();
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--skip-build" => options.skip_build = true,
                    "--version" => {
                        options.version = Some(args.next().context("Missing --version value")?)
                    }
                    "--source-directory" => {
                        options.source = Some(PathBuf::from(
                            args.next().context("Missing --source-directory value")?,
                        ))
                    }
                    "--output-directory" => {
                        options.output =
                            PathBuf::from(args.next().context("Missing --output-directory value")?)
                    }
                    "--help" | "-h" => {
                        println!(
                            "cargo dist [--skip-build] [--version VERSION] [--source-directory PATH] [--output-directory PATH]"
                        );
                        return Ok(());
                    }
                    _ => bail!("Unknown argument: {arg}"),
                }
            }
            package::create(&root(), &options)?;
        }
        _ => bail!("Usage: cargo dist [options]"),
    }
    Ok(())
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn command_output(command: &mut Command) -> Result<String> {
    let output = command
        .output()
        .with_context(|| format!("Could not start {command:?}"))?;
    if !output.status.success() {
        bail!(
            "Command failed: {command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}
