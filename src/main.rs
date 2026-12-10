use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "sazare-ig",
    version,
    about = "A lightweight FHIR IG build tool"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build a complete IG from a project directory
    Build {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Resolve package dependencies
    Resolve {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Generate snapshots for StructureDefinitions
    Snapshot {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Validate all resources
    Validate {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Render HTML pages only
    Render {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Create the FHIR npm package (.tgz) only
    Package {
        /// Path to the IG project directory
        dir: PathBuf,
    },
    /// Generate TypeScript/Zod schemas from StructureDefinitions
    Codegen {
        /// Path to the IG project directory
        dir: PathBuf,
    },
}

fn run(command: Commands) -> sazare_ig::error::Result<()> {
    match command {
        Commands::Build { dir } => sazare_ig::build::build(&dir),
        Commands::Resolve { dir } => {
            let project = sazare_ig::ig::IgProject::load(&dir)?;
            let packages = sazare_ig::pipeline::resolve::resolve_all(&project)?;
            for pkg in &packages {
                println!("  {} @ {} -> {:?}", pkg.name, pkg.version, pkg.path);
            }
            Ok(())
        }
        Commands::Snapshot { dir } => {
            let mut project = sazare_ig::ig::IgProject::load(&dir)?;
            let packages = sazare_ig::pipeline::resolve::resolve_all(&project)?;
            sazare_ig::pipeline::snapshot::generate_all_snapshots(&mut project, &packages)?;
            let snap_dir = dir.join("intermediate").join("snapshot");
            std::fs::create_dir_all(&snap_dir)?;
            for sd in project.resources_of_type("StructureDefinition") {
                let id = sd.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
                let path = snap_dir.join(format!("StructureDefinition-{}.json", id));
                std::fs::write(&path, serde_json::to_string_pretty(sd)?)?;
            }
            Ok(())
        }
        Commands::Validate { dir } => {
            let project = sazare_ig::ig::IgProject::load(&dir)?;
            // Load terminology for binding validation
            let packages = sazare_ig::pipeline::resolve::resolve_all(&project).unwrap_or_default();
            let mut terminology = sazare_ig::pipeline::terminology::TerminologyService::new();
            terminology.load_from_project(&project);
            terminology.load_from_packages(&packages);
            let issues = sazare_ig::pipeline::validate::validate(&project, Some(&terminology));
            for issue in &issues {
                println!("{}", issue);
            }
            if issues
                .iter()
                .any(|i| i.severity == sazare_ig::pipeline::validate::Severity::Error)
            {
                std::process::exit(1);
            }
            Ok(())
        }
        Commands::Render { dir } => {
            let project = sazare_ig::ig::IgProject::load(&dir)?;
            let output_dir = dir.join("output");
            sazare_ig::pipeline::render::render(&project, &output_dir)
        }
        Commands::Package { dir } => {
            let project = sazare_ig::ig::IgProject::load(&dir)?;
            let output_dir = dir.join("output");
            sazare_ig::pipeline::package::package(&project, &output_dir)
        }
        Commands::Codegen { dir } => {
            let mut project = sazare_ig::ig::IgProject::load(&dir)?;
            let packages = sazare_ig::pipeline::resolve::resolve_all(&project)?;
            sazare_ig::pipeline::snapshot::generate_all_snapshots(&mut project, &packages)?;
            let output_dir = dir.join("output");
            sazare_ig::pipeline::codegen::codegen(&project, &output_dir)
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .init();

    let cli = Cli::parse();

    if let Err(e) = run(cli.command) {
        tracing::error!("Error: {}", e);
        std::process::exit(1);
    }
}
