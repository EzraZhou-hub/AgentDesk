use agentdesk_ledger::{Filter, Report, Status, Tool, Totals};
use std::{
    fmt::Display,
    io::{self, Write},
};

fn safe(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}

fn name(label: Option<&str>) -> String {
    label.map(safe).unwrap_or_else(|| "（未知）".into())
}

fn number(n: Option<impl Display>) -> String {
    n.map(|n| n.to_string()).unwrap_or_else(|| "未知".into())
}

fn totals(t: &Totals) -> String {
    format!(
        "{}  输入 {}  输出 {}  缓存输入 {}  推理输出 {}",
        t.total,
        t.input,
        t.output,
        number(t.cached_input),
        number(t.reasoning_output)
    )
}

fn reason(rule: &str) -> &str {
    match rule {
        "cumulative_delta" => "累计差值",
        "answer_usage" => "每次回答的用量",
        "partial_answer" => "回答没有写完，输出只记到开头",
        "copied_history" => "另一份日志已计入",
        "missing_baseline" => "缺少基线",
        "unknown_inheritance" => "分叉继承量未确认",
        "overlapping_session" => "同会话记录分歧",
        "unchanged" => "累计未变化",
        "last_conflict" => "差值与单次用量冲突",
        "total_mismatch" => "总量与输入输出不符",
        "missing_time" => "缺少有效时间",
        "ambiguous_interval" => "无法确定日期或上下文归属",
        "invalid_json" => "损坏行",
        "unfinished_line" => "末行未写完",
        "missing_info" => "缺少统计信息",
        "unknown_format" => "未知记录格式",
        "invalid_counts" => "计数缺失或格式错误",
        "invalid_subset" => "子项超出所属计数",
        "overflow" => "计数溢出",
        "rollback" => "累计回退",
        "untrusted_sequence" => "累计序列已中断",
        "invalid_session" => "会话标识缺失或冲突",
        "invalid_baseline" => "基线无效",
        "unverified_usage_record" => "独立用量记录尚未验证",
        "damaged_archive" => "压缩包损坏或不完整",
        other => other,
    }
}

pub fn write_report(out: &mut impl Write, report: &Report) -> io::Result<()> {
    let q = &report.query;
    let range = match (q.start, q.end) {
        (Some(start), Some(end)) if start == end => end.to_string(),
        (Some(start), Some(end)) => format!("{start} 至 {end}"),
        _ => "全部日期".into(),
    };
    let mode = if report.synthetic {
        "合成样例"
    } else {
        "本地日志"
    };
    writeln!(
        out,
        "AgentDesk  {mode}  |  {range}（本地时间）  |  扫描于 {}",
        report.scanned_at
    )?;
    for root in &report.roots {
        writeln!(out, "扫描目录  {}", safe(&root.to_string_lossy()))?;
    }
    for (key, filter) in [
        ("项目", &q.project),
        ("模型", &q.model),
        ("会话", &q.session),
    ] {
        match filter {
            Filter::Any => {}
            Filter::Unknown => writeln!(out, "筛选{key}  （未知）")?,
            Filter::Exact(label) => writeln!(out, "筛选{key}  {}", safe(label))?,
        }
    }
    writeln!(out, "\n确认用量  {}", totals(&report.confirmed))?;
    writeln!(
        out,
        "纳入 {} 条  待核对 {} 条  排除 {} 条  其中无日期 {} 条",
        report.included, report.review, report.excluded, report.undated
    )?;
    if report.events.is_empty() {
        writeln!(out, "当前条件下无统计事件。")?;
    }
    if !report.daily.is_empty() {
        writeln!(out, "\n每日确认用量（仅列有记录的日期）")?;
        for bucket in &report.daily {
            writeln!(
                out,
                "{}  {}  待核对 {}",
                bucket.day,
                totals(&bucket.usage),
                bucket.review
            )?;
        }
    }
    for (label, groups) in [
        ("项目", &report.projects),
        ("模型", &report.models),
        ("会话", &report.sessions),
    ] {
        if groups.is_empty() {
            continue;
        }
        writeln!(out, "\n{label}排名")?;
        for (i, g) in groups.iter().enumerate() {
            writeln!(
                out,
                "{:>3}. {}  {}",
                i + 1,
                name(g.name.as_deref()),
                totals(&g.usage)
            )?;
        }
    }
    writeln!(out, "\n逐条明细")?;
    for e in &report.events {
        let status = match e.status {
            Status::Included => "纳入",
            Status::Excluded => "排除",
            Status::Review => "待核对",
        };
        let count = e
            .counted_total
            .map(|n| n.to_string())
            .unwrap_or_else(|| "—".into());
        writeln!(
            out,
            "{status}  {count}  {}  {}  会话 {}  模型 {}  思考强度 {}  项目 {}",
            reason(e.rule),
            name(e.timestamp.as_deref()),
            name(e.session.as_deref()),
            name(e.model.as_deref()),
            name(e.reasoning_effort.as_deref()),
            name(e.project.as_deref())
        )?;
        write!(
            out,
            "    {} 第 {} 行",
            safe(&e.file.to_string_lossy()),
            e.line
        )?;
        if let Some(line) = e.baseline_line {
            match &e.baseline_file {
                Some(file) => {
                    let file = safe(&file.to_string_lossy());
                    write!(out, "  基线 {file} 第 {line} 行")?;
                }
                None => write!(out, "  基线第 {line} 行")?,
            }
        }
        if let Some(d) = e.delta {
            let (input, output) = (d.input_tokens, d.output_tokens);
            match e.tool {
                Tool::Codex => write!(out, "  输入差 {input}  输出差 {output}")?,
                Tool::Claude => write!(
                    out,
                    "  输入 {input}  输出 {output}  缓存写入 {}",
                    number(e.written)
                )?,
            }
        }
        writeln!(out)?;
    }
    writeln!(
        out,
        "\n全量来源 {} 份，完整副本 {} 份",
        report.sources.len(),
        report.duplicates
    )?;
    for s in &report.sources {
        let path = safe(&s.file.to_string_lossy());
        if let Some(original) = &s.duplicate_of {
            writeln!(
                out,
                "完整副本  {path}  同 {}",
                safe(&original.to_string_lossy())
            )?;
        } else if let (Some(other), Some(line)) = (&s.shared_with, s.shared_through_line) {
            let other = safe(&other.to_string_lossy());
            match s.tool {
                Tool::Codex => {
                    writeln!(out, "共享前缀  {path}  至第 {line} 行与 {other} 一致")?;
                }
                Tool::Claude => {
                    writeln!(out, "复制的历史  {path}  至第 {line} 行，已计入 {other}")?;
                }
            }
        }
    }
    writeln!(out, "仅统计可确认的日志用量，不代表订阅额度或账单。")
}
