//! Runs the whole pipeline against a local copy of the index with made-up filings.

use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use nordfilings::esef::Client;
use nordfilings::ingest::{Scope, Summary, rebuild, sync};
use nordfilings::lake::Lake;
use nordfilings::mapping::Mapping;
use nordfilings::query::{Cell, Source, Statements};
use nordfilings::store::Store;
use nordfilings::{api, mcp};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt as _;

const EXEMPEL: &str = "EXEMPEL00000000000A1";
const ESIMERKKI: &str = "ESIMERKKI000000000B2";

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn millions(n: i64) -> Option<Decimal> {
    Some(Decimal::from(n * 1_000_000))
}

async fn index_server() -> String {
    let file = |name: &'static str| {
        axum::routing::get(move || async move {
            std::fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures")
                    .join(name),
            )
            .unwrap()
        })
    };
    let app = Router::new()
        .route("/indexes/filings-2022.json", file("index.json"))
        .route("/indexes/filings-2023.json", file("index-2023.json"))
        .route(
            &format!("/{EXEMPEL}/2022-12-31/ESEF/SE/0/exempel.json"),
            file("exempel-2022.json"),
        )
        .route(
            &format!("/{EXEMPEL}/2023-12-31/ESEF/SE/0/exempel.json"),
            file("exempel-2023.json"),
        )
        .route(
            &format!("/{ESIMERKKI}/2022-12-31/ESEF/FI/0/esimerkki.json"),
            file("esimerkki-2022.json"),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

struct World {
    dir: TempDir,
    store: Store,
    mapping: Mapping,
    summary: Summary,
}

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut world = Self {
            store: Store::open(&dir.path().join("test.db")).unwrap(),
            dir,
            mapping: Mapping::ifrs(),
            summary: Summary::default(),
        };
        world.summary = world.sync(&index_server().await).await;
        world
    }

    async fn sync(&mut self, base: &str) -> Summary {
        let scope = Scope {
            years: vec![2024, 2023, 2022],
            countries: ["SE", "FI", "NO"].map(String::from).into(),
            company: None,
            limit: None,
        };
        let client = Client::new(base, "nordfilings-tests").unwrap();
        let lake = Lake::new(self.dir.path().join("lake"));
        sync(&client, &lake, &mut self.store, &self.mapping, &scope)
            .await
            .unwrap()
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("test.db")
    }

    fn statements(&self, company: &str, as_of: Option<&str>) -> Statements {
        self.store
            .statements(&self.mapping, company, as_of.map(date), None)
            .unwrap()
            .unwrap()
    }
}

fn cell<'a>(s: &'a Statements, item: &str, end: &str) -> Option<&'a Cell> {
    let column = s.periods.iter().position(|p| p.end == date(end))?;
    s.items.iter().find(|row| row.id == item)?.cells[column].as_ref()
}

#[tokio::test]
async fn sync_stores_each_filing_once() {
    let mut world = World::new().await;
    let expected = Summary {
        listed: 4,
        new: 3,
        already_stored: 0,
        without_data: 1,
        failed: vec![],
    };
    assert_eq!(world.summary, expected);
    let again = world.sync(&index_server().await).await;
    assert_eq!((again.new, again.already_stored), (0, 3));
}

#[tokio::test]
async fn as_of_returns_only_what_was_known_then() {
    let world = World::new().await;

    let today = world.statements(EXEMPEL, None);
    assert_eq!(today.periods.len(), 3);
    let revenue = cell(&today, "revenue", "2022-12-31").unwrap();
    assert_eq!((revenue.amount, revenue.restated), (millions(960), true));
    let profit = cell(&today, "net_profit", "2022-12-31").unwrap();
    assert_eq!((profit.amount, profit.restated), (millions(111), false));

    // The 2023 report was published on 18 March 2024.
    let before = world.statements(EXEMPEL, Some("2024-03-17"));
    assert_eq!(before.periods.len(), 2);
    let revenue = cell(&before, "revenue", "2022-12-31").unwrap();
    assert_eq!((revenue.amount, revenue.restated), (millions(1000), false));
    assert_eq!(
        before.filings.len(),
        2,
        "the interface needs the later filing for its timeline"
    );

    let on_the_day = world.statements(EXEMPEL, Some("2024-03-18"));
    assert_eq!(
        cell(&on_the_day, "revenue", "2022-12-31").unwrap().amount,
        millions(960)
    );
    assert!(world.statements(EXEMPEL, Some("2020-01-01")).periods.is_empty());
}

#[tokio::test]
async fn explains_tagged_and_computed_values() {
    let world = World::new().await;
    let explain = |item: &str| {
        world
            .store
            .explain(&world.mapping, EXEMPEL, item, date("2022-12-31"), None)
            .unwrap()
            .unwrap()
    };

    let revenue = explain("revenue");
    let Source::Tagged { concept, facts, .. } = &revenue.source else {
        panic!("revenue is tagged");
    };
    assert_eq!(concept, "ifrs-full:Revenue");
    assert_eq!(facts.len(), 1);
    let link = facts[0].link.as_deref().unwrap();
    assert!(
        link.contains("2023-12-31") && link.contains("ixbrlviewer.html#f-fact-"),
        "{link}"
    );
    assert_eq!(
        revenue.history.iter().map(|v| v.restated).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(revenue.checks.len(), 1);

    let net_debt = explain("net_debt");
    assert_eq!(net_debt.amount, millions(280));
    let Source::Formula { inputs, absent } = &net_debt.source else {
        panic!("net debt is computed");
    };
    assert_eq!(inputs.len(), 3);
    assert_eq!(absent.len(), 2);
    assert_eq!(
        inputs
            .iter()
            .map(|i| i.weight * i.amount.unwrap())
            .sum::<Decimal>(),
        net_debt.amount.unwrap()
    );
}

#[tokio::test]
async fn failed_checks_flag_the_numbers_and_show_in_the_quality_report() {
    let world = World::new().await;
    let s = world.statements(ESIMERKKI, None);
    assert!(cell(&s, "cost_of_sales", "2022-12-31").unwrap().flagged);
    assert!(!cell(&s, "net_profit", "2022-12-31").unwrap().flagged);

    let quality = world.store.quality(&world.mapping, None, 10).unwrap();
    assert_eq!((quality.filings, quality.checked, quality.clean), (3, 3, 2));
    assert_eq!(quality.failures.len(), 1);
    assert_eq!(quality.failures[0].check.id, "gross_profit");
    assert!(
        quality.failures[0]
            .check
            .hint
            .as_deref()
            .unwrap()
            .contains("wrong sign")
    );
    let sweden = world.store.quality(&world.mapping, Some("SE"), 10).unwrap();
    assert_eq!((sweden.filings, sweden.clean), (2, 2));
}

#[tokio::test]
async fn rebuild_applies_a_new_mapping_without_downloading() {
    let mut world = World::new().await;
    world.mapping.version = "next".into();
    world.mapping.items.retain(|i| i.id != "trade_working_capital");
    assert_eq!(rebuild(&mut world.store, &world.mapping).unwrap(), 3);
    let revenue = world
        .store
        .explain(&world.mapping, EXEMPEL, "revenue", date("2023-12-31"), None)
        .unwrap()
        .unwrap();
    assert_eq!(revenue.filing.mapping_version.as_deref(), Some("next"));
    assert_eq!(revenue.amount, millions(1100));
}

#[tokio::test]
async fn unmapped_concepts_include_issuer_extensions() {
    let world = World::new().await;
    let unmapped = world.store.unmapped_concepts(&world.mapping, 10).unwrap();
    assert_eq!(unmapped, [("ext:InsurancePremiums".to_owned(), 1)]);
}

#[tokio::test]
async fn http_api_answers_and_reports_errors() {
    let world = World::new().await;
    let app = api::router(world.database(), world.mapping.clone(), None);
    let get = |path: String| {
        let app = app.clone();
        async move {
            let response = app
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&body).unwrap_or_default())
        }
    };

    let (status, page) = get("/api/companies?q=exem".into()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 1);
    assert_eq!(page["companies"][0]["name"], "Exempel AB");
    assert_eq!(page["companies"][0]["revenue"], "1100000000");

    let (status, s) = get(format!(
        "/api/companies/{EXEMPEL}/statements?as_of=2023-12-31&years=1"
    ))
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["periods"], json!([{ "end": "2022-12-31", "currency": "SEK" }]));

    let (status, _) = get(format!("/api/companies/{EXEMPEL}/values/ebitda/2023-12-31")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        get("/api/companies/NOBODY/statements".into()).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get("/api/nothing".into()).await.0, StatusCode::NOT_FOUND);
    let bad_date = get(format!("/api/companies/{EXEMPEL}/statements?as_of=yesterday")).await;
    assert_eq!(bad_date.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mcp_server_lists_and_runs_tools() {
    let world = World::new().await;
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let server = mcp::Server::new(world.database(), world.mapping.clone());
    tokio::spawn(async move { server.serve(theirs).await.unwrap().waiting().await });
    let client = ().serve(ours).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "data_quality",
            "explain_value",
            "get_statements",
            "search_companies"
        ]
    );

    let call = |company: &'static str| {
        let args = json!({ "company": company, "item": "revenue", "period_end": "2023-12-31" });
        client.call_tool(
            CallToolRequestParams::new("explain_value").with_arguments(args.as_object().unwrap().clone()),
        )
    };
    let answer = serde_json::to_value(call("exempel ab").await.unwrap()).unwrap();
    let text = answer["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap()["amount"],
        "1100000000"
    );

    let answer = serde_json::to_value(call("e").await.unwrap()).unwrap();
    assert_eq!(answer["isError"], true);
    assert!(
        answer["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("several companies")
    );
}
