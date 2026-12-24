use super::{sources::Source, *};
use agentdesk_ledger::Filter;
use agentdesk_scanner::{Mode, Progress, Request};
use std::{collections::BTreeMap, fs, io::Write, time::Instant};

const MARKERS: [&str; 3] = [
    "sk-demo-AD-only-0928",
    "AD_PRIVATE_MESSAGE_6710",
    "AD_TOOL_RESULT_2479",
];

fn inventory(dir: &Path) -> BTreeMap<PathBuf, blake3::Hash> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let hash = blake3::hash(&fs::read(&path).unwrap());
            (path, hash)
        })
        .collect()
}

fn inspect(dir: &Path) -> u64 {
    let mut bytes = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            bytes += inspect(&path);
        } else {
            let data = fs::read(path).unwrap();
            bytes += data.len() as u64;
            for marker in MARKERS {
                assert!(
                    !data.windows(marker.len()).any(|w| w == marker.as_bytes()),
                    "private payload retained"
                );
            }
        }
    }
    bytes
}

#[test]
#[ignore = "release benchmark with 10,000 local files"]
fn trial_10k() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("source");
    let data = tmp.path().join("profile");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&data).unwrap();
    let path = |i| src.join(format!("{i:05}.jsonl"));
    let fixture = include_str!("../../../fixtures/minimal/a.jsonl");
    let mut bytes = 0;
    for i in 0..10000 {
        let mut log = fixture
            .replace("\"A\"", &format!("\"session-{i}\""))
            .replace("alpha", &format!("project-{}", i % 100))
            .replace("sample-1", &format!("model-{}", i % 5));
        if !log.ends_with('\n') {
            log.push('\n');
        }
        log.push_str(&format!("{}\n{}\n",
            json!({"type":"response_item","payload":{"type":"message","content":[{"type":"input_text","text":format!("{} {}", MARKERS[0],MARKERS[1])}]}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","output":MARKERS[2]}})));
        bytes += log.len();
        fs::write(path(i), log).unwrap();
    }
    let request = |mode| Request {
        tool: Tool::Codex,
        roots: vec![src.clone()],
        data_dir: data.clone(),
        synthetic: false,
        mode,
    };
    let run = |mode| {
        let start = Instant::now();
        let out = request(mode).run(&Cancel::default(), |_| {}).unwrap();
        println!(
            "{mode:?} {}ms {:?}",
            start.elapsed().as_millis(),
            out.info.counts
        );
        Source {
            tool: Tool::Codex,
            root: src.clone(),
            ledger: out.ledger,
            cache: out.info,
        }
    };
    println!("source_bytes={bytes}");
    let before = inventory(&src);
    let first = run(Mode::Refresh);
    assert_eq!(first.cache.counts.full, 10000);
    assert_eq!(
        first
            .ledger
            .query(Query::default())
            .unwrap()
            .confirmed
            .total,
        7_000_000
    );
    drop(first);
    let again = run(Mode::Refresh);
    assert_eq!(again.cache.counts.unchanged, 10000);
    drop(again.ledger);
    assert_eq!(inventory(&src), before);
    println!("cache_bytes={}", inspect(&data));
    let extra = r#"{"timestamp":"2026-12-15T10:02:00+08:00","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1700,"output_tokens":350,"total_tokens":2050,"cached_input_tokens":900,"reasoning_output_tokens":80},"last_token_usage":{"input_tokens":100,"output_tokens":50,"total_tokens":150,"cached_input_tokens":0,"reasoning_output_tokens":0}}}}"#;
    for i in 0..100 {
        writeln!(
            fs::OpenOptions::new().append(true).open(path(i)).unwrap(),
            "{extra}"
        )
        .unwrap();
    }
    let expected = inventory(&src);
    let cancel = Cancel::default();
    let mut cancelled = false;
    let failed = request(Mode::Refresh).run(&cancel, |p| {
        if matches!(p, Progress::Reading { completed: 200, .. }) {
            cancelled = true;
            cancel.cancel();
        }
    });
    assert!(cancelled && failed.is_err());
    assert_eq!(
        run(Mode::Cached)
            .ledger
            .query(Query::default())
            .unwrap()
            .confirmed
            .total,
        7_000_000
    );
    let changed = run(Mode::Refresh);
    assert_eq!(changed.cache.counts.appended, 100);
    let report = |s: &Source| {
        let mut r = s.ledger.query(Query::default()).unwrap();
        assert_eq!(
            (r.confirmed.total, r.included, r.review),
            (7_015_000, 10100, 10000)
        );
        r.scanned_at.clear();
        blake3::hash(&serde_json::to_vec(&r).unwrap())
    };
    let digest = report(&changed);
    drop(changed);
    let cached = vec![Arc::new(run(Mode::Cached))];
    assert_eq!(report(&cached[0]), digest);
    for (name, model, total) in [
        ("all", Filter::Any, 7_015_000),
        ("model", Filter::Exact("model-1".into()), 1_403_000),
    ] {
        let mut times = Vec::new();
        for _ in 0..10 {
            let start = Instant::now();
            let view = View {
                tool: None,
                range: Query {
                    model: model.clone(),
                    ..Default::default()
                },
                day: None,
                status: "all".into(),
                page: 0,
                section: "events".into(),
            };
            let value = summarize(&cached, view, &data).unwrap();
            let encoded = serde_json::to_vec(&value).unwrap();
            times.push(start.elapsed().as_micros());
            assert_eq!(value["report"]["confirmed"]["total"], total);
            for marker in MARKERS {
                assert!(
                    !encoded
                        .windows(marker.len())
                        .any(|w| w == marker.as_bytes())
                );
            }
        }
        times.sort();
        println!("{name}_us={times:?}");
    }
    drop(cached);
    assert_eq!(report(&run(Mode::Rebuild)), digest);
    println!("final_cache_bytes={}", inspect(&data));
    agentdesk_scanner::clear_cache(&data).unwrap();
    assert!(!data.join("data/usage.sqlite3").exists());
    assert_eq!(inventory(&src), expected);
}
