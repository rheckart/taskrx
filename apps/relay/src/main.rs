//! Binary entrypoint for `taskrx-relay` (`serve` and `migrate-convex`).

use std::path::PathBuf;

use taskrx_relay::db::RelayDb;
use taskrx_relay::migrate::{MigrateArgs, run_migration};
use taskrx_relay::{AppState, RelayConfig, RelayError, build_router, now_ms, spawn_mailbox_poller};

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("taskrx-relay error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), RelayError> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None | Some("serve") => serve().await,
        Some("migrate-convex") => {
            let parsed = parse_migrate_args(args)?;
            let report = run_migration(&parsed, now_ms())?;
            println!("Migration complete:");
            println!("  userId:                 {}", report.user_id);
            println!("  email:                  {}", report.email);
            println!("  reminders_imported:     {}", report.reminders_imported);
            println!("  instances_imported:     {}", report.instances_imported);
            println!("  notices_imported:       {}", report.notices_imported);
            println!("  watch_sources_imported: {}", report.watch_sources_imported);
            println!("  total_events:           {}", report.total_events);
            println!("  events_inserted:        {}", report.events_inserted);
            println!("  events_skipped:         {}", report.events_skipped);
            println!("  latest_seq:             {}", report.latest_seq);
            println!("  watched_emails_count:   {}", report.watched_emails_count);
            println!(
                "  mailbox_cursor:         {}",
                report
                    .mailbox_cursor
                    .map_or_else(|| "none".to_string(), |c| c.to_string())
            );
            Ok(())
        }
        Some("-h") | Some("--help") | Some("help") => {
            print_usage();
            Ok(())
        }
        Some(other) => Err(RelayError::BadRequest(format!(
            "Unknown subcommand '{other}'. Use `serve` or `migrate-convex`."
        ))),
    }
}

async fn serve() -> Result<(), RelayError> {
    let config = RelayConfig::from_env();
    let db = RelayDb::open(&config.db_path)?;
    let listen_addr = config.listen_addr.clone();
    let state = AppState::new(db, config)?;

    let _poller = spawn_mailbox_poller(state.clone());

    let listener = tokio::net::TcpListener::bind(&listen_addr).await?;
    eprintln!("[taskrx-relay] listening on {listen_addr}");

    let app = build_router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

fn parse_migrate_args(mut args: impl Iterator<Item = String>) -> Result<MigrateArgs, RelayError> {
    let mut input: Option<PathBuf> = None;
    let mut email: Option<String> = None;
    let mut user_id: Option<String> = None;
    let mut recovery_key: Option<String> = None;
    let mut db: Option<PathBuf> = None;

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            "--input" => input = Some(PathBuf::from(next_value(&mut args, "--input")?)),
            "--email" => email = Some(next_value(&mut args, "--email")?),
            "--user-id" => user_id = Some(next_value(&mut args, "--user-id")?),
            "--recovery-key" => recovery_key = Some(next_value(&mut args, "--recovery-key")?),
            "--db" => db = Some(PathBuf::from(next_value(&mut args, "--db")?)),
            unknown => {
                return Err(RelayError::BadRequest(format!(
                    "Unknown flag '{unknown}' for migrate-convex"
                )));
            }
        }
    }

    Ok(MigrateArgs {
        input: input.ok_or_else(|| RelayError::BadRequest("Missing --input <path>".to_string()))?,
        email: email.ok_or_else(|| RelayError::BadRequest("Missing --email <email>".to_string()))?,
        user_id,
        recovery_key: recovery_key
            .ok_or_else(|| RelayError::BadRequest("Missing --recovery-key <TRXK-...>".to_string()))?,
        db: db.ok_or_else(|| RelayError::BadRequest("Missing --db <sqlite-path>".to_string()))?,
    })
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, RelayError> {
    args.next()
        .ok_or_else(|| RelayError::BadRequest(format!("Missing value for {flag}")))
}

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         taskrx-relay [serve]\n  \
         taskrx-relay migrate-convex --input <path> --email <email> [--user-id <id>] --recovery-key <TRXK-...> --db <sqlite-path>"
    );
}
