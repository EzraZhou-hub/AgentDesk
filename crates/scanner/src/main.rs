mod text;
use agentdesk_scanner::{Mode, Progress, Request, ScanInfo, clear_cache};
use serde::Serialize;
#[derive(Serialize)]
struct Output<'a> {
    #[serde(flatten)]
    report: &'a agentdesk_ledger::Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache: Option<&'a ScanInfo>,
}

#[cfg(windows)]
fn listen_for_cancel(cancel: agentdesk_scanner::Cancel) {
    use windows_sys::Win32::System::Console::{CTRL_C_EVENT, SetConsoleCtrlHandler};
    static CANCEL: std::sync::OnceLock<agentdesk_scanner::Cancel> = std::sync::OnceLock::new();
    unsafe extern "system" fn handler(code: u32) -> i32 {
        if code == CTRL_C_EVENT
            && let Some(token) = CANCEL.get()
        {
            token.cancel();
            return 1;
        }
        0
    }
    let _ = CANCEL.set(cancel);
    // Windows calls this static callback on a separate thread. It only sets an atomic flag.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

use agentdesk_ledger::{Filter, Ledger, Query, Tool, claude};
use chrono::{Days, Local, NaiveDate};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};

const HELP: &str = "agentdesk-ledger [选项] <目录> [目录...]
只读扫描 JSONL 及 Codex 压缩的 .jsonl.zst。默认输出 JSON，未指定日期时统计所有日期。
  --claude                     目录中是 Claude Code 的日志，不加时按 Codex 日志读取
  --data-dir <目录>            启用 SQLite，数据目录须已存在且与来源分离
  --progress                   在标准错误中显示扫描进度，Ctrl+C 可取消
  --rebuild                    忽略旧记录，完整重建本次范围
  --cached                     查看同一组来源上次完成的账本
  --clear-cache                配合 --data-dir 单独使用，清空全部统计缓存
  --text                       输出中文报告
  --day today|YYYY-MM-DD       选择本地日期
  --days 7|30                  取截至 --day 的连续自然日，默认截至今天
  --project <完整路径>         精确筛选项目
  --model <名称>               精确筛选模型
  --session <标识>             精确筛选会话
  --unknown-model              只看未知模型
  --unknown-project            只看未知项目
  --synthetic                  仅用于认可测试样例的基线
输出含本机路径，请勿公开。";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let mut query = Query::default();
    let mut end: Option<NaiveDate> = None;
    let mut days = None;
    let mut roots = Vec::new();
    let mut data_dir: Option<PathBuf> = None;
    let mut mode = Mode::Refresh;
    let (mut clear, mut progress) = (false, false);
    let (mut synthetic, mut as_text) = (false, false);
    let mut tool = Tool::Codex;
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .and_then(|v| v.into_string().ok())
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or(HELP)
        };
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!("{HELP}");
                return Ok(());
            }
            Some("--") => {
                roots.extend(args.map(PathBuf::from));
                break;
            }
            Some("--data-dir") if data_dir.is_none() => data_dir = Some(PathBuf::from(value()?)),
            Some("--progress") => progress = true,
            Some("--cached") if mode == Mode::Refresh => mode = Mode::Cached,
            Some("--rebuild") if mode == Mode::Refresh => mode = Mode::Rebuild,
            Some("--clear-cache") => clear = true,
            Some("--synthetic") => synthetic = true,
            Some("--text") => as_text = true,
            Some("--claude") => tool = Tool::Claude,
            Some("--day") if end.is_none() => {
                let day = value()?;
                end = Some(if day == "today" {
                    Local::now().date_naive()
                } else {
                    day.parse().map_err(|_| "日期应为 YYYY-MM-DD 或 today")?
                });
            }
            Some("--days") if days.is_none() => {
                days = Some(match value()?.as_str() {
                    "7" => 7,
                    "30" => 30,
                    _ => return Err("--days 仅支持 7 或 30".into()),
                });
            }
            Some("--project") if matches!(query.project, Filter::Any) => {
                query.project = Filter::Exact(value()?)
            }
            Some("--model") if matches!(query.model, Filter::Any) => {
                query.model = Filter::Exact(value()?)
            }
            Some("--session") if matches!(query.session, Filter::Any) => {
                query.session = Filter::Exact(value()?)
            }
            Some("--unknown-project") if matches!(query.project, Filter::Any) => {
                query.project = Filter::Unknown
            }
            Some("--unknown-model") if matches!(query.model, Filter::Any) => {
                query.model = Filter::Unknown
            }
            Some(s) if s.starts_with('-') => return Err(HELP.into()),
            _ => roots.push(PathBuf::from(arg)),
        }
    }
    if clear {
        if env::args_os().len() != 4 {
            return Err(HELP.into());
        }
        clear_cache(&data_dir.ok_or(HELP)?)?;
        println!("统计缓存已清空。");
        return Ok(());
    }
    if roots.is_empty() || (data_dir.is_none() && (mode != Mode::Refresh || progress)) {
        return Err(HELP.into());
    }
    if end.is_some() || days.is_some() {
        let end = end.unwrap_or_else(|| Local::now().date_naive());
        query.start = Some(
            end.checked_sub_days(Days::new(days.unwrap_or(1) - 1))
                .ok_or("日期超出范围")?,
        );
        query.end = Some(end);
    }
    let (ledger, cache) = if let Some(data_dir) = data_dir {
        let job = Request {
            tool,
            roots,
            synthetic,
            data_dir,
            mode,
        }
        .start(move |event| {
            if progress {
                match event {
                    Progress::Discovering => eprintln!("正在枚举来源，Ctrl+C 取消"),
                    Progress::Reading { completed, total } => {
                        eprintln!("已处理 {completed}/{total} 份文件")
                    }
                    Progress::Committing => eprintln!("正在提交账本"),
                }
            }
        });
        #[cfg(windows)]
        listen_for_cancel(job.cancel.clone());
        let outcome = job.wait()?;
        if let Some(warning) = &outcome.info.warning {
            eprintln!("注意：{warning}。显示上次完整结果，本轮未更新。");
        }
        (outcome.ledger, Some(outcome.info))
    } else if tool == Tool::Claude {
        (claude::read(&roots, synthetic)?, None)
    } else {
        (Ledger::read(&roots, synthetic)?, None)
    };
    let report = ledger.query(query)?;
    if report.sources.is_empty() {
        eprintln!("所选目录下没有 JSONL 文件");
    }
    if report.damaged > 0 {
        eprintln!(
            "注意：{} 份压缩日志损坏或不完整，只统计了能读出的部分。",
            report.damaged
        );
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    if as_text {
        if let Some(cache) = &cache {
            let c = cache.counts;
            match cache.status {
                "fresh" => writeln!(
                    out,
                    "本次扫描  完整解析 {}  追加 {}  复用 {}  移除 {}",
                    c.full, c.appended, c.unchanged, c.removed
                )?,
                "stale" => writeln!(out, "来源不可用，以下是上次完整结果，数据可能已过期。")?,
                _ => writeln!(out, "正在查看上次完整结果。")?,
            }
            for b in &cache.bindings {
                writeln!(
                    out,
                    "已选目录  {}  →  {}",
                    b.selected.display(),
                    b.resolved.display()
                )?;
            }
            for alias in &cache.file_aliases {
                writeln!(
                    out,
                    "同一文件  {}  →  {}",
                    alias.selected.display(),
                    alias.resolved.display()
                )?;
            }
        }
        text::write_report(&mut out, &report)?;
    } else {
        serde_json::to_writer_pretty(
            &mut out,
            &Output {
                report: &report,
                cache: cache.as_ref(),
            },
        )?;
        writeln!(out)?;
    }
    out.flush()?;
    Ok(())
}
