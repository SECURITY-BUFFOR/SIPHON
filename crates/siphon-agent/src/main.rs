//! `siphon-agent` command line: enroll | run | status | stop | resume | uninstall

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};
use siphon_agent::store::{self, Store};
use siphon_agent::{Agent, Options, Status, enroll, uninstall, user};
use siphon_protocol::message::logs_messages;
use tokio::signal::unix::{SignalKind, signal};
use tracing::Level;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

/// The libraries for HTTP/2 and TLS warn about every connection of an attacker or a scanner: that
/// would fill the log.
const LOGGED: &str = "info,h2=error,rustls=error";

#[derive(Parser)]
#[command(
    name = "siphon-agent",
    version,
    about = "Serves campaign pages for a SIPHON server"
)]
struct Cli {
    /// Where the agent keeps its data
    #[arg(long, global = true, default_value = uninstall::FOLDER)]
    folder: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make this machine an agent of a SIPHON server
    Enroll {
        /// Address of SIPHON, such as https://siphon.example.com
        server: String,
        /// From the command that SIPHON shows for a new agent
        code: String,
        /// The only key to accept from the server, as sha256//…
        #[arg(long)]
        pin: Option<String>,
        /// Although it is an agent already
        #[arg(long)]
        again: bool,
    },
    /// Accept the certificate that SIPHON has now, for an agent that is set up already
    Trust {
        /// Address of SIPHON, as it was at the setup
        server: String,
        /// The only key to accept, as sha256//…; without it, only certificates that this machine
        /// trusts by itself
        #[arg(long)]
        pin: Option<String>,
    },
    /// Run the agent
    Run,
    /// Say how the agent is; fails when it is not connected
    Status,
    /// Stop serving on this machine at once, until `resume`
    Stop,
    /// Serve again after `stop`
    Resume,
    /// Remove the agent from this machine: its program, its data and its user
    Uninstall {
        /// Although it holds results that SIPHON does not have: they are lost
        #[arg(long)]
        discard_results: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let done = if let Command::Uninstall { discard_results } = cli.command {
        uninstall::uninstall(&cli.folder, discard_results).map(|()| ExitCode::SUCCESS)
    } else {
        // Before anything else: a file that root made would be out of the agent's reach later, and
        // threads keep the rights they were started with.
        user::give_up_root().and_then(|()| {
            user::allow_many_files();
            tokio::runtime::Runtime::new()?.block_on(carry_out(&cli))
        })
    };
    match done {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn carry_out(cli: &Cli) -> Result<ExitCode> {
    let folder = &cli.folder;
    match &cli.command {
        Command::Enroll {
            server,
            code,
            pin,
            again,
        } => {
            let new = enroll::enroll(folder, server, code, pin.as_deref(), *again).await?;
            println!("This machine is now an agent of {}.", new.server);
        }
        Command::Trust { server, pin } => enroll::trust(folder, server, pin.as_deref())?,
        Command::Run => run(folder).await?,
        Command::Status => return status(folder),
        Command::Stop => {
            let store = Store::open(folder)?;
            store.expect_identity()?;
            store.set_stopped_here(true)?;
            println!("Nothing is served on this machine until: siphon-agent resume");
        }
        Command::Resume => {
            let store = Store::open(folder)?;
            store.expect_identity()?;
            store.set_stopped_here(false)?;
            println!("The agent serves again what SIPHON wants.");
        }
        Command::Uninstall { .. } => unreachable!("done as root"),
    }
    Ok(ExitCode::SUCCESS)
}

async fn run(folder: &Path) -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(LOGGED));
    let harmless =
        filter_fn(|about| *about.level() != Level::TRACE || !logs_messages(about.target()));
    tracing_subscriber::registry()
        .with(filter)
        .with(harmless)
        .with(fmt::layer().with_writer(std::io::stderr))
        .init();
    let (mut interrupt, mut terminate) = (
        signal(SignalKind::interrupt())?,
        signal(SignalKind::terminate())?,
    );
    let agent = Agent::start(folder, Options::default()).await?;
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    agent.stop().await;
    Ok(())
}

fn status(folder: &Path) -> Result<ExitCode> {
    let store = Store::open(folder)?;
    let identity = store.expect_identity()?;
    let running = store::lock(folder).is_err();
    let said: Status = serde_json::from_str(&store.status()?).unwrap_or_default();
    let connected = said.connected_since.filter(|_| running);

    println!("Server:     {}", identity.server);
    println!("Agent:      {}", identity.agent);
    println!("Version:    {}", siphon_agent::VERSION);
    match (running, connected, said.problem) {
        (false, ..) => println!("Connection: the agent is not running"),
        (true, Some(since), _) => {
            println!("Connection: since {}", since.format("%Y-%m-%d %H:%M UTC"));
        }
        (true, None, Some(problem)) => println!("Connection: none. {problem}"),
        (true, None, None) => println!("Connection: none yet"),
    }
    if store.stopped_here()? {
        println!("Serving:    stopped on this machine. To go on: siphon-agent resume");
    }
    println!("Waiting:    {} results for SIPHON", store.held()?);
    if running {
        for port in &said.report.ports {
            let problem = port.problem.as_deref().unwrap_or("ready");
            println!("Port {:<6} {problem}", format!("{}:", port.port));
        }
        for problem in &said.report.problems {
            println!("Problem:    {problem}");
        }
    }
    Ok(if connected.is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
