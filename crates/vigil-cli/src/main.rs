use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use tracing::{error, info};
use vigil_core::checkpoint::{IncidentCheckpoint, TelemetryCheckpoint};
use vigil_core::merkle;
use vigil_core::store::ForgeStore;
use vigil_core::{init_sqlite_pool, run_incident_pipeline};
use vigil_sync::car::CarExporter;

mod bulk_ops;
mod proof;

#[derive(Parser)]
#[command(name = "vigil")]
#[command(about = "Operational Incident Intelligence Platform with Merkle-backed replay")]
struct Cli {
    #[arg(long, default_value = "./vigil_data")]
    db_path: String,
    #[arg(long)]
    incident_db: Option<String>,
    #[arg(long, default_value = "node-local")]
    node_id: String,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Write {
        #[arg(short, long)]
        sensor: String,
        #[arg(short, long)]
        value: f64,
    },
    Log {
        #[arg(short, long)]
        sensor: String,
        #[arg(short = 'n', long, default_value_t = 10)]
        limit: usize,
    },
    Verify {
        #[arg(short, long)]
        sensor: String,
        /// Independently retained telemetry checkpoint
        #[arg(long)]
        checkpoint: Option<PathBuf>,
    },
    /// Capture a verified sensor prefix for independent retention
    CheckpointTelemetry {
        #[arg(short, long)]
        sensor: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Capture audit and action rows from a known-good incident database
    CheckpointIncident {
        #[arg(short, long)]
        incident: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Compare an incident database with an independently retained checkpoint
    VerifyIncident {
        #[arg(short, long)]
        incident: String,
        #[arg(long)]
        checkpoint: PathBuf,
    },
    Bench {
        #[arg(long, default_value_t = 10000)]
        count: usize,
    },
    Export {
        #[arg(short, long)]
        output: String,
    },
    Import {
        #[arg(short, long)]
        file: String,
    },
    Daemon {
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Base URL of another Vigil node to announce to, e.g. http://10.0.0.5:8080 (repeatable)
        #[arg(long = "peer")]
        peers: Vec<String>,
        /// Seconds between mesh announcements to peers
        #[arg(long, default_value_t = 10)]
        announce_interval_secs: u64,
    },
    /// Generate simulated historical data
    Generate {
        #[arg(short, long)]
        sensor: String,
        #[arg(short, long, default_value_t = 1000)]
        count: usize,
        #[arg(long, default_value = "temperature")]
        sensor_type: String,
    },
    /// Simulate complete production line
    SimulateLine {
        #[arg(short, long)]
        line: String,
    },
    /// Seed demo data into Sled, SQLite, and exported sample files
    SeedDemo,
    /// Run every core claim end to end in a temporary workspace and write a PASS/FAIL report
    Proof {
        #[arg(long, default_value = "artifacts/latest")]
        out: String,
    },
    /// Run the incident pipeline against current telemetry and context
    Detect,
    /// Create an operator account (bcrypt password; stored in SQLite)
    CreateUser {
        #[arg(short, long)]
        username: String,
        #[arg(short, long)]
        password: String,
        #[arg(long, default_value = "operator")]
        role: String,
        #[arg(long, default_value = "default")]
        tenant: String,
    },
}

fn write_checkpoint(output: &Path, contents: &[u8]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)
        .with_context(|| format!("create checkpoint {}", output.display()))?;
    file.write_all(contents)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

async fn existing_incident_db(path: &str) -> Result<sqlx::SqlitePool> {
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .read_only(true);
    Ok(sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    run_cli(Cli::parse()).await
}

async fn run_cli(cli: Cli) -> Result<()> {
    let incident_db = cli
        .incident_db
        .clone()
        .unwrap_or_else(|| format!("{}/vigil.db", cli.db_path));

    if let Commands::Proof { out } = &cli.command {
        let passed = proof::run(out).await?;
        std::process::exit(if passed { 0 } else { 1 });
    }

    match cli.command {
        Commands::CheckpointIncident { incident, output } => {
            let db = existing_incident_db(&incident_db).await?;
            let checkpoint = IncidentCheckpoint::capture(&db, &incident).await?;
            write_checkpoint(&output, &serde_json::to_vec_pretty(&checkpoint)?)?;
            println!("Captured incident checkpoint for {incident}");
        }
        Commands::VerifyIncident {
            incident,
            checkpoint,
        } => {
            let db = existing_incident_db(&incident_db).await?;
            let checkpoint: IncidentCheckpoint =
                serde_json::from_reader(std::fs::File::open(checkpoint)?)?;
            checkpoint.verify(&db, &incident).await?;
            println!("Incident evidence matches the checkpoint for {incident}");
        }
        Commands::Daemon {
            port,
            peers,
            announce_interval_secs,
        } => {
            let store = Arc::new(Mutex::new(ForgeStore::new(&cli.db_path)?));
            let db = init_sqlite_pool(&incident_db).await?;
            {
                let store_guard = store.lock().await;
                vigil_core::simulation::seed_demo_environment(&db, &store_guard, "./data").await?;
                match run_incident_pipeline(&db, &store_guard).await {
                    Ok(summary) => info!(
                        "Incident pipeline initialized: {} incidents from {} events",
                        summary.created_incident_ids.len(),
                        summary.events_processed
                    ),
                    // Exiting here would also hide the incidents, the audit trail and the
                    // error itself. Every telemetry route reports the damage.
                    Err(error) => error!("No detection ran at startup: {error:#}"),
                }
            }
            let (tx, _rx) = tokio::sync::broadcast::channel(256);
            let require_auth = std::env::var("VIGIL_REQUIRE_AUTH")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let enforce_tenant_scope = std::env::var("VIGIL_ENFORCE_TENANT_SCOPE")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let slack_env = std::env::var("VIGIL_SLACK_WEBHOOK_URL").ok();
            let slack_db = vigil_core::get_app_setting(&db, "slack_webhook_url")
                .await
                .ok()
                .flatten();
            let slack_initial = slack_env.or(slack_db);
            let gossip = std::sync::Arc::new(vigil_p2p::GossipEngine::new(cli.node_id.clone()));
            let state = Arc::new(vigil_web::AppState {
                store: store.clone(),
                db,
                node_id: cli.node_id.clone(),
                tx,
                require_auth,
                enforce_tenant_scope,
                gossip,
                mesh_token: std::env::var("VIGIL_MESH_TOKEN")
                    .ok()
                    .filter(|t| !t.is_empty()),
                slack_webhook: std::sync::Arc::new(tokio::sync::RwLock::new(slack_initial)),
            });
            if !peers.is_empty() {
                info!("Announcing to {} mesh peer(s)", peers.len());
                vigil_web::spawn_mesh_announcer(
                    state.clone(),
                    peers,
                    std::time::Duration::from_secs(announce_interval_secs.max(1)),
                );
            }
            let app = vigil_web::create_router(state);
            let addr = format!("0.0.0.0:{}", port);
            info!("Daemon starting on http://{}", addr);
            println!("Vigil UI: http://localhost:{port}");
            axum::serve(tokio::net::TcpListener::bind(&addr).await?, app).await?;
        }
        cmd => {
            let store = ForgeStore::new(&cli.db_path)?;
            match cmd {
                Commands::Daemon { .. }
                | Commands::Proof { .. }
                | Commands::CheckpointIncident { .. }
                | Commands::VerifyIncident { .. } => {
                    unreachable!("handled before the store is opened")
                }
                Commands::Write { sensor, value } => {
                    let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
                    let hash = store.put(&sensor, value, ts)?;
                    println!("✓ Written {} = {} (hash {}...)", sensor, value, &hash[..16]);
                }
                Commands::Log { sensor, limit } => {
                    let hist = store.get_history(&sensor, limit)?;
                    println!("History for {}:", sensor);
                    for n in hist {
                        println!(
                            "  [{}] {} | {}...",
                            n.timestamp_ns,
                            n.value,
                            &n.data_hash[..16]
                        );
                    }
                }
                Commands::CheckpointTelemetry { sensor, output } => {
                    let checkpoint = TelemetryCheckpoint::capture(&store, &sensor)?;
                    write_checkpoint(&output, &serde_json::to_vec_pretty(&checkpoint)?)?;
                    println!("Captured telemetry checkpoint for {sensor}");
                }
                Commands::Verify {
                    sensor,
                    checkpoint: Some(checkpoint),
                } => {
                    let checkpoint: TelemetryCheckpoint =
                        serde_json::from_reader(std::fs::File::open(checkpoint)?)?;
                    let count = checkpoint.verify(&store, &sensor)?;
                    println!("Verified {count} nodes and the checkpoint for {sensor}");
                }
                Commands::Verify {
                    sensor,
                    checkpoint: None,
                } => match merkle::verify_chain(&sensor, &store) {
                    Ok((count, root)) => {
                        println!("✓ Verified {} nodes, root {}...", count, &root[..16])
                    }
                    Err(e) => {
                        eprintln!("✗ Verification failed: {}", e);
                        std::process::exit(1);
                    }
                },
                Commands::Bench { count } => {
                    use indicatif::ProgressBar;
                    let pb = ProgressBar::new(count as u64);
                    let start = std::time::Instant::now();
                    for i in 0..count {
                        store.put("bench", i as f64, i as u64)?;
                        pb.inc(1);
                    }
                    pb.finish();
                    let dur = start.elapsed();
                    println!(
                        "{} writes in {:.2}s ({:.0} ops/sec)",
                        count,
                        dur.as_secs_f64(),
                        count as f64 / dur.as_secs_f64()
                    );
                }
                Commands::Export { output } => {
                    let file = std::fs::File::create(&output)?;
                    let n = CarExporter::export_all(&store, file)?;
                    println!("✓ Exported {} nodes to {}", n, output);
                }
                Commands::Import { file } => {
                    let file = std::fs::File::open(&file)?;
                    let r = CarExporter::import(&store, file)?;
                    println!("✓ Imported {} (skipped {})", r.imported, r.skipped);
                }
                Commands::Generate {
                    sensor,
                    count,
                    sensor_type,
                } => {
                    println!("Generating {} historical data points for {}", count, sensor);
                    bulk_ops::generate_history(&store, &sensor, count, &sensor_type)?;
                }
                Commands::SimulateLine { line } => {
                    bulk_ops::simulate_line(&store, &line)?;
                }
                Commands::SeedDemo => {
                    let db = init_sqlite_pool(&incident_db).await?;
                    vigil_core::simulation::seed_demo_environment(&db, &store, "./data").await?;
                    println!("✓ Seeded demo data into local store, SQLite, and ./data exports");
                }
                Commands::Detect => {
                    let db = init_sqlite_pool(&incident_db).await?;
                    let summary = run_incident_pipeline(&db, &store).await?;
                    println!(
                        "✓ Incident pipeline complete: {} incidents created from {} events ({} invalid raw events)",
                        summary.created_incident_ids.len(),
                        summary.events_processed,
                        summary.invalid_events
                    );
                }
                Commands::CreateUser {
                    username,
                    password,
                    role,
                    tenant,
                } => {
                    let db = init_sqlite_pool(&incident_db).await?;
                    let id = vigil_core::create_operator(&db, &username, &password, &role, &tenant)
                        .await?;
                    println!("✓ Created operator {} ({})", username, id);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    async fn run(dir: &Path, args: &[&str]) -> Result<()> {
        let mut cli_args = vec![
            OsString::from("vigil"),
            OsString::from("--db-path"),
            dir.as_os_str().to_owned(),
        ];
        cli_args.extend(args.iter().map(|arg| OsString::from(*arg)));
        run_cli(Cli::try_parse_from(cli_args)?).await
    }

    #[tokio::test]
    async fn telemetry_checkpoint_cli_detects_incomplete_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let original_dir = dir.path().join("original");
        let incomplete_dir = dir.path().join("incomplete");
        let checkpoint = dir.path().join("retained.json");
        let checkpoint_file = checkpoint.to_str().context("test path is not UTF-8")?;
        {
            let original = ForgeStore::new(&original_dir)?;
            let incomplete = ForgeStore::new(&incomplete_dir)?;
            original.put("press", 10.0, 1)?;
            original.put("press", 20.0, 2)?;
            incomplete.put("press", 10.0, 1)?;
        }
        let capture = ["checkpoint-telemetry", "-s", "press", "-o", checkpoint_file];
        run(&original_dir, &capture).await?;
        assert!(run(&original_dir, &capture).await.is_err());

        run(&incomplete_dir, &["verify", "-s", "press"]).await?;
        let args = ["verify", "-s", "press", "--checkpoint", checkpoint_file];
        run(&original_dir, &args).await?;
        assert!(run(&incomplete_dir, &args).await.is_err());
        Ok(())
    }
}
