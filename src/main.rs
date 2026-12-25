use std::io::{self, IsTerminal, Write};
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use rust_decimal::Decimal;
use tracing_subscriber::EnvFilter;

use nordfilings::http::Http;
use nordfilings::ingest::{Scope, Summary, rebuild, sync_esef, sync_norway, sync_sweden};
use nordfilings::lake::Lake;
use nordfilings::mapping::Mapping;
use nordfilings::query::{Explanation, Period, Quality, Source, Statements};
use nordfilings::store::Store;
use nordfilings::{api, esef, mcp, norway};

/// Nordic company financial statements, normalised and traceable to the filed fact.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Folder for the raw filings and the database.
    #[arg(long, env = "NORDFILINGS_DATA", default_value = "data", global = true)]
    data: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download the annual reports of listed companies. Only new reports are fetched.
    Sync(SyncArgs),
    /// Download the accounts of Norwegian companies, private ones included.
    SyncNorway(SyncNorwayArgs),
    /// Read the annual reports of Swedish limited companies from files you downloaded.
    ///
    /// Get the weekly files at https://vardefulla-datamangder.bolagsverket.se/arsredovisningar/
    SyncSweden {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Find companies by name or LEI.
    Search {
        text: String,
        #[arg(long)]
        country: Option<String>,
    },
    /// Print the statements of a company.
    Statements {
        /// Company name or LEI.
        company: String,
        #[arg(long, default_value_t = 5)]
        years: usize,
        /// Only use filings known on this day.
        #[arg(long)]
        as_of: Option<Date>,
        #[arg(long, value_enum, default_value_t = Format::Table)]
        format: Format,
    },
    /// Trace one number to the filed fact.
    Explain {
        /// Company name or LEI.
        company: String,
        /// Item id, such as revenue or net_debt.
        item: String,
        /// Last day of the fiscal year.
        period_end: Date,
        #[arg(long)]
        as_of: Option<Date>,
        #[arg(long)]
        json: bool,
    },
    /// Report how many filings pass each accounting identity.
    Quality {
        #[arg(long)]
        country: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List concepts the mapping does not use yet, most common first.
    Unmapped {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Apply the current mapping to every stored filing, without downloading.
    Rebuild,
    /// Start the HTTP API and the web interface.
    Serve {
        #[arg(long, env = "NORDFILINGS_LISTEN", default_value = "127.0.0.1:8080")]
        listen: SocketAddr,
        /// Folder with the built web interface.
        #[arg(long, env = "NORDFILINGS_WEB", default_value = "web/dist")]
        web: PathBuf,
    },
    /// Start the MCP server on standard input and output.
    Mcp,
}

#[derive(Args)]
struct SyncArgs {
    /// Years in which the reporting period ends. Default: the last three.
    #[arg(long, value_delimiter = ',')]
    year: Vec<i32>,
    #[arg(long, value_delimiter = ',', default_value = "SE,NO,DK,FI,IS")]
    country: Vec<String>,
    /// Only companies whose name contains this text, or one LEI.
    #[arg(long)]
    company: Option<String>,
    /// Stop after this many reports.
    #[arg(long)]
    limit: Option<usize>,
    #[command(flatten)]
    agent: Agent,
    #[arg(long, default_value = esef::BASE_URL, hide = true)]
    base_url: String,
}

#[derive(Args)]
#[command(group = clap::ArgGroup::new("which").required(true).multiple(true))]
struct SyncNorwayArgs {
    /// Organisation numbers.
    #[arg(group = "which")]
    numbers: Vec<String>,
    /// Companies whose name contains these words.
    #[arg(long, group = "which", conflicts_with = "numbers")]
    name: Option<String>,
    /// Companies with at least this many employees.
    #[arg(long, group = "which", conflicts_with = "numbers")]
    min_employees: Option<u32>,
    /// Companies in this industry, as a Norwegian code such as 62 or 62.100.
    #[arg(long, group = "which", conflicts_with = "numbers")]
    industry: Option<String>,
    /// Stop after this many companies.
    #[arg(long, default_value_t = 100)]
    limit: usize,
    #[command(flatten)]
    agent: Agent,
    #[arg(long, default_value = norway::BASE_URL, hide = true)]
    base_url: String,
}

#[derive(Args)]
struct Agent {
    /// Sent with every request. filings.xbrl.org asks heavy users to include a contact.
    #[arg(long, env = "NORDFILINGS_USER_AGENT", default_value = concat!("nordfilings/", env!("CARGO_PKG_VERSION")))]
    user_agent: String,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Table,
    Csv,
    Json,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Standard output carries results and MCP messages, so logs go to standard error.
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_target(false)
        .init();

    let database = cli.data.join("nordfilings.db");
    let lake = Lake::new(cli.data.join("lake"));
    let mapping = Mapping::bundled();
    match cli.command {
        Command::Sync(args) => {
            let this_year = i32::from(ZonedDateTime::now().year());
            let scope = Scope {
                years: match args.year.is_empty() {
                    true => (this_year - 2..=this_year).rev().collect(),
                    false => args.year,
                },
                countries: args.country.iter().map(|c| c.trim().to_uppercase()).collect(),
                company: args.company,
                limit: args.limit,
            };
            let http = Http::new(&args.agent.user_agent)?;
            let client = esef::Client {
                http: &http,
                base: args.base_url,
            };
            let mut store = Store::open(&database)?;
            report(sync_esef(&client, &lake, &mut store, &mapping, &scope).await?)?;
        }
        Command::SyncNorway(args) => {
            let http = Http::new(&args.agent.user_agent)?;
            let client = norway::Client {
                http: &http,
                base: args.base_url,
            };
            let mut units = Vec::new();
            for number in &args.numbers {
                units.push(client.unit(number).await?);
            }
            if units.is_empty() {
                let filter = norway::Filter {
                    name: args.name,
                    min_employees: args.min_employees,
                    industry: args.industry,
                };
                units = client.search(&filter, args.limit).await?;
            }
            tracing::info!(companies = units.len(), "reading accounts");
            let mut store = Store::open(&database)?;
            report(sync_norway(&client, &lake, &mut store, &mapping, units).await?)?;
        }
        Command::SyncSweden { files } => {
            let mut store = Store::open(&database)?;
            report(sync_sweden(&files, &lake, &mut store, &mapping)?)?;
        }
        Command::Search { text, country } => {
            let page = Store::open(&database)?.companies(&text, country.as_deref(), 50, 0)?;
            for row in &page.companies {
                let latest = row.period_end.map(|d| d.to_string()).unwrap_or_default();
                println!(
                    "{}  {}  {latest:10}  {}",
                    row.company.id, row.company.country, row.company.name
                );
            }
            if page.total as usize > page.companies.len() {
                println!("{} more", page.total as usize - page.companies.len());
            }
        }
        Command::Statements {
            company,
            years,
            as_of,
            format,
        } => {
            let store = Store::open(&database)?;
            let company = mcp::resolve(&store, &company)?;
            let statements = store
                .statements(&mapping, &company.id, as_of, Some(years))?
                .context("the company has no filings")?;
            match format {
                Format::Table => print_table(&statements)?,
                Format::Csv => print_csv(&statements)?,
                Format::Json => println!("{}", serde_json::to_string_pretty(&statements)?),
            }
        }
        Command::Explain {
            company,
            item,
            period_end,
            as_of,
            json,
        } => {
            let store = Store::open(&database)?;
            let company = mcp::resolve(&store, &company)?;
            let explanation = store
                .explain(&mapping, &company.id, &item, period_end, as_of)?
                .with_context(|| {
                    format!("{} has no {item} for the year ending {period_end}", company.name)
                })?;
            match json {
                true => println!("{}", serde_json::to_string_pretty(&explanation)?),
                false => print_explanation(&explanation)?,
            }
        }
        Command::Quality { country, json } => {
            let quality = Store::open(&database)?.quality(&mapping, country.as_deref(), 20)?;
            match json {
                true => println!("{}", serde_json::to_string_pretty(&quality)?),
                false => print_quality(&quality)?,
            }
        }
        Command::Unmapped { limit } => {
            for (concept, filings) in Store::open(&database)?.unmapped_concepts(&mapping, limit)? {
                println!("{filings:6}  {concept}");
            }
        }
        Command::Rebuild => {
            let count = rebuild(&mut Store::open(&database)?, &mapping)?;
            println!("rebuilt {count} filings with mapping {}", mapping.version);
        }
        Command::Serve { listen, web } => {
            Store::open(&database)?;
            let web = web.join("index.html").exists().then_some(web);
            if web.is_none() {
                tracing::warn!("the web interface is not built, serving the API only");
            }
            let listener = tokio::net::TcpListener::bind(listen).await?;
            tracing::info!("listening on http://{}", listener.local_addr()?);
            axum::serve(listener, api::router(database, mapping, web.as_deref()))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
        }
        Command::Mcp => mcp::serve(mcp::Server::new(database, mapping)).await?,
    }
    Ok(())
}

fn report(summary: Summary) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&summary)?);
    if !summary.failed.is_empty() {
        bail!("{} could not be read, see the log above", summary.failed.len());
    }
    Ok(())
}

/// Units of `step` with one decimal, or the plain number for amounts per share.
fn short(amount: Decimal, step: u32, per_share: bool) -> String {
    if per_share {
        return amount.round_dp(2).to_string();
    }
    let text = (amount / Decimal::from(step)).round_dp(1).to_string();
    let (sign, digits) = text.strip_prefix('-').map_or(("", text.as_str()), |d| ("-", d));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(' ');
        }
        grouped.push(c);
    }
    format!("{sign}{grouped}.{fraction}")
}

fn print_table(s: &Statements) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{} ({}), {}",
        s.company.name, s.company.country, s.company.id
    )?;
    let small = s
        .items
        .iter()
        .filter(|row| row.id == "revenue" || row.id == "total_assets")
        .flat_map(|row| row.cells.iter().flatten().filter_map(|c| c.amount))
        .all(|a| a < Decimal::from(100_000_000));
    let (step, name) = if small {
        (1_000, "Thousands")
    } else {
        (1_000_000, "Millions")
    };
    writeln!(
        out,
        "{name}, except per share. ! part of a failed check, * restated, ? contradicting facts\n"
    )?;
    write!(out, "{:42}", "")?;
    for p in &s.periods {
        write!(out, "{:>16}", format!("{} {}", p.end, p.currency))?;
    }
    writeln!(out)?;
    let months = |p: &Period| {
        let days = p.start?.duration_until(p.end).as_hours() / 24 + 1;
        Some((days as f64 / 30.44).round() as i64).filter(|&m| m != 12)
    };
    if s.periods.iter().any(|p| months(p).is_some()) {
        write!(out, "{:42}", "")?;
        for p in &s.periods {
            let length = months(p).map_or_else(String::new, |m| format!("{m} months"));
            write!(out, "{length:>16}")?;
        }
        writeln!(out)?;
    }
    let mut statement = None;
    for row in &s.items {
        if statement
            .replace(row.statement)
            .is_some_and(|previous| previous != row.statement)
        {
            writeln!(out)?;
        }
        write!(out, "{:42}", row.label)?;
        for cell in &row.cells {
            let text = match cell {
                None => String::new(),
                Some(c) => {
                    let mark = if c.flagged {
                        "!"
                    } else if c.restated {
                        "*"
                    } else {
                        " "
                    };
                    let amount = c
                        .amount
                        .map_or("?".into(), |a| short(a, step, row.id.starts_with("eps_")));
                    format!("{amount}{mark}")
                }
            };
            write!(out, "{text:>16}")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn print_csv(s: &Statements) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "lei,item,period_end,currency,amount,filing,flagged,restated")?;
    for row in &s.items {
        for (period, cell) in s.periods.iter().zip(&row.cells) {
            if let Some(c) = cell {
                let amount = c.amount.map(|a| a.to_string()).unwrap_or_default();
                writeln!(
                    out,
                    "{},{},{},{},{amount},{},{},{}",
                    s.company.id, row.id, period.end, period.currency, c.filing, c.flagged, c.restated
                )?;
            }
        }
    }
    Ok(())
}

fn print_explanation(e: &Explanation) -> Result<()> {
    let mut out = io::stdout().lock();
    let number = |a: Option<Decimal>| a.map_or("contradicting facts".into(), |a| a.to_string());
    writeln!(
        out,
        "{}, {}, year ending {}",
        e.company.name, e.label, e.period_end
    )?;
    writeln!(out, "{} {} (± {})", number(e.amount), e.unit, e.margin)?;
    match &e.source {
        Source::Tagged { concept, note, facts } => {
            writeln!(out, "\nTagged as {concept}")?;
            if let Some(note) = note {
                writeln!(out, "  {note}")?;
            }
            for f in facts {
                writeln!(out, "  fact {} = {}", f.fact.id, f.fact.value)?;
                if let Some(link) = &f.link {
                    writeln!(out, "  {link}")?;
                }
            }
        }
        Source::Formula { inputs, absent } => {
            writeln!(out, "\nComputed from")?;
            for i in inputs {
                let sign = if i.weight.is_sign_negative() { "-" } else { "+" };
                writeln!(out, "  {sign} {} {}", i.label, number(i.amount))?;
            }
            for label in absent {
                writeln!(out, "  not reported, counted as zero: {label}")?;
            }
        }
    }
    writeln!(
        out,
        "\nFiling {} ({} {})",
        e.filing.id, e.filing.known_basis, e.filing.known_on
    )?;
    for c in &e.checks {
        let verdict = if c.passed { "holds" } else { "FAILS" };
        writeln!(
            out,
            "Check {verdict}: {} (off by {}, allowed {})",
            c.label, c.difference, c.tolerance
        )?;
    }
    if e.history.len() > 1 {
        writeln!(out, "\nHistory")?;
        for v in &e.history {
            let mark = if v.restated { "  restated" } else { "" };
            writeln!(out, "  {}  {}  {}{mark}", v.known_on, number(v.amount), v.filing)?;
        }
    }
    Ok(())
}

fn print_quality(q: &Quality) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{} filings, {} with checks that could run, {} pass all of them\n",
        q.filings, q.checked, q.clean
    )?;
    for c in q.checks.iter().filter(|c| c.passed + c.failed > 0) {
        let run = c.passed + c.failed;
        let share = 100.0 * f64::from(c.passed) / f64::from(run);
        writeln!(out, "{share:5.1}%  {:5} of {run:5}  {}", c.passed, c.label)?;
    }
    Ok(())
}
