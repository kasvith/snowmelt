#![deny(clippy::all)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::builder::PossibleValuesParser;
use clap::{Args, Parser, Subcommand};
use snowmelt::{
  compile, emit, explain, summary, Compiled, Conventions, Output, INPUTS, KINDS, OUTPUTS,
};

/// The keys of `Conventions`, for a reader who has only the binary.
const SETTINGS: &str = "\
Settings: a `snowmelt.toml` beside the definition, or `--conventions <file>`. Every key is optional.
  package        Name of the generated package
  strip          Prefix removed from every path before objects are found: \"/api\"
  ids            How an id name ends, one then many: [\"Id\", \"Ids\"]
  keys           Names that are ids as they are: [\"isbn\"]
  tenant         Objects on every record, so a field that names one is no link: [\"user\"]
  queries        POSTs that only read, planned and written as queries
  settled        Mutations that refresh when they fail too
  [invalidates]  Mutation = objects or queries it makes stale, beside what the plan finds
  [resets]       Mutation = objects or queries whose cached data it drops
  [keeps]        Mutation = objects or queries it leaves as they are
  [only]         Mutation = the only objects or queries it makes stale; [] for none
  [removes]      Mutation = objects it deletes, by the id in its path; [] for none
  [writes]       Mutation = [], which keeps its answer out of cached queries

Guide: https://github.com/kasvith/snowmelt/blob/main/docs/usage.md";

/// Compiles an API description into a data package with a refresh plan.
#[derive(Parser)]
#[command(name = "snowmelt", version, after_help = SETTINGS)]
struct Cli {
  #[command(subcommand)]
  command: Command,
}

#[derive(Subcommand)]
enum Command {
  /// Write the files and print a summary.
  Build {
    definition: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[command(flatten)]
    with: With,
    /// Fail when a warning of this kind exists. The files are still written.
    #[arg(long, value_parser = KINDS)]
    deny: Vec<String>,
  },
  /// Print one operation and every operation its plan joins it with.
  Explain {
    definition: PathBuf,
    operation: String,
    #[command(flatten)]
    with: With,
  },
  /// Fail when the files in `--out` differ from what `build` would write.
  Check {
    definition: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[command(flatten)]
    with: With,
  },
}

#[derive(Args)]
struct With {
  /// The settings file; `snowmelt --help` lists its keys. Default: a `snowmelt.toml` beside the
  /// definition.
  #[arg(long)]
  conventions: Option<PathBuf>,
  /// The kind of description. Default: the kind the text is.
  #[arg(long, value_parser = PossibleValuesParser::new(INPUTS.map(|input| input.name())))]
  format: Option<String>,
  /// What to write. The plan, and so `explain`, is the same for every target.
  #[arg(long, value_parser = PossibleValuesParser::new(OUTPUTS.map(|output| output.name())), default_value = OUTPUTS[0].name())]
  target: String,
}

/// Exit 1: the work is done and something is wrong with it. Exit 2: the work could not be done.
enum Failure {
  Found,
  Stopped(String),
}

fn main() -> ExitCode {
  match run(Cli::parse().command) {
    Ok(()) => ExitCode::SUCCESS,
    Err(Failure::Found) => ExitCode::from(1),
    Err(Failure::Stopped(message)) => {
      std::io::stderr()
        .write_all(format!("snowmelt: {message}\n").as_bytes())
        .ok();
      ExitCode::from(2)
    }
  }
}

fn run(command: Command) -> Result<(), Failure> {
  match command {
    Command::Build {
      definition,
      out,
      with,
      deny,
    } => {
      let (compiled, output) = load(&definition, &with)?;
      let emitted = emit(&compiled, output, &file_name(&definition));
      for (path, text) in &emitted.files {
        let file = out.join(path);
        if let Some(folder) = file.parent() {
          fs::create_dir_all(folder).map_err(|error| stopped(folder, error))?;
        }
        fs::write(&file, text).map_err(|error| stopped(&file, error))?;
      }
      say(&format!(
        "{}  wrote    {}\n",
        summary(&compiled, &emitted.warnings),
        out.display()
      ));
      let denied: Vec<&str> = emitted
        .warnings
        .iter()
        .filter(|warning| deny.contains(&warning.kind))
        .map(|warning| warning.kind.as_str())
        .collect();
      if denied.is_empty() {
        Ok(())
      } else {
        let line = format!("snowmelt: denied: {}\n", denied.join(", "));
        std::io::stderr().write_all(line.as_bytes()).ok();
        Err(Failure::Found)
      }
    }
    Command::Explain {
      definition,
      operation,
      with,
    } => {
      let (compiled, _) = load(&definition, &with)?;
      say(&explain(&compiled, &operation).map_err(Failure::Stopped)?);
      Ok(())
    }
    Command::Check {
      definition,
      out,
      with,
    } => {
      let (compiled, output) = load(&definition, &with)?;
      let files = emit(&compiled, output, &file_name(&definition)).files;
      let mut wrong = Vec::new();
      for (path, text) in &files {
        match fs::read(out.join(path)) {
          Err(_) => wrong.push(format!("missing    {path}")),
          Ok(found) if found != text.as_bytes() => wrong.push(format!("different  {path}")),
          Ok(_) => {}
        }
      }
      let mut present = Vec::new();
      list(&out, "", &mut present);
      for path in present {
        if !files.iter().any(|(known, _)| *known == path) {
          wrong.push(format!("extra      {path}"));
        }
      }
      if wrong.is_empty() {
        say(&format!(
          "  check    {} files are up to date\n",
          files.len()
        ));
        return Ok(());
      }
      say(&(wrong.join("\n") + "\n"));
      Err(Failure::Found)
    }
  }
}

/// Prints without the panic `print!` gives when the reader has gone: `snowmelt explain … | head`.
fn say(text: &str) {
  std::io::stdout().write_all(text.as_bytes()).ok();
}

fn file_name(path: &Path) -> String {
  path
    .file_name()
    .map(|name| name.to_string_lossy().into_owned())
    .unwrap_or_default()
}

fn stopped(path: &Path, error: impl std::fmt::Display) -> Failure {
  Failure::Stopped(format!("{}: {error}", path.display()))
}

fn load(definition: &Path, with: &With) -> Result<(Compiled, &'static dyn Output), Failure> {
  let beside = definition.with_file_name("snowmelt.toml");
  let conventions = match &with.conventions {
    Some(path) => Some(read_conventions(path)?),
    None if beside.is_file() => Some(read_conventions(&beside)?),
    None => None,
  };
  let text = fs::read_to_string(definition).map_err(|error| stopped(definition, error))?;
  let input = snowmelt::input(with.format.as_deref(), &text).map_err(Failure::Stopped)?;
  let compiled =
    compile(&text, input, conventions.as_ref()).map_err(|error| stopped(definition, error))?;
  let output = snowmelt::output(&with.target).map_err(Failure::Stopped)?;
  Ok((compiled, output))
}

fn read_conventions(path: &Path) -> Result<Conventions, Failure> {
  let text = fs::read_to_string(path).map_err(|error| stopped(path, error))?;
  Conventions::from_toml(&text).map_err(|error| stopped(path, error))
}

/// Every file under `folder` by its path inside it, without names that start with `.`.
fn list(folder: &Path, prefix: &str, out: &mut Vec<String>) {
  let Ok(entries) = fs::read_dir(folder) else {
    return;
  };
  for entry in entries.flatten() {
    let name = entry.file_name().to_string_lossy().into_owned();
    if name.starts_with('.') {
      continue;
    }
    let path = format!("{prefix}{name}");
    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
      list(&entry.path(), &format!("{path}/"), out);
    } else {
      out.push(path);
    }
  }
}
