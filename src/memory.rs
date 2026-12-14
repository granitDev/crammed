use std::collections::HashMap;
use std::fs;

#[derive(Debug, Clone)]
pub struct MemorySnapshot {
    pub usage_ratio: f64,
    pub top_apps: Vec<(String, u64)>,
}

pub fn sample() -> MemorySnapshot {
    let usage_ratio = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo(&s))
        .unwrap_or(0.0);

    let top_apps = collect_top_apps(3);

    MemorySnapshot {
        usage_ratio,
        top_apps,
    }
}

fn parse_meminfo(content: &str) -> Option<f64> {
    let mut total_kb: Option<u64> = None;
    let mut available_kb: Option<u64> = None;
    let mut free_kb: u64 = 0;
    let mut buffers_kb: u64 = 0;
    let mut cached_kb: u64 = 0;

    for line in content.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value = || {
            rest.split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
        };
        match key {
            "MemTotal" => total_kb = value(),
            "MemAvailable" => available_kb = value(),
            "MemFree" => free_kb = value().unwrap_or(0),
            "Buffers" => buffers_kb = value().unwrap_or(0),
            "Cached" => cached_kb = value().unwrap_or(0),
            _ => {}
        }
    }

    let total = total_kb?;
    if total == 0 {
        return Some(0.0);
    }
    let available = available_kb.unwrap_or(free_kb + buffers_kb + cached_kb);
    let used = total.saturating_sub(available);
    Some((used as f64 / total as f64).clamp(0.0, 1.0))
}

fn collect_top_apps(limit: usize) -> Vec<(String, u64)> {
    let mut by_name: HashMap<String, u64> = HashMap::new();

    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let status_path = entry.path().join("status");
        let Ok(content) = fs::read_to_string(status_path) else {
            continue;
        };
        if let Some((status_name, rss_kb)) = parse_proc_status(&content) {
            if rss_kb > 0 {
                let app_name = exe_name(&entry.path()).unwrap_or(status_name);
                *by_name.entry(app_name).or_insert(0) += rss_kb;
            }
        }
    }

    let mut apps: Vec<(String, u64)> = by_name.into_iter().collect();
    apps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    apps.truncate(limit);
    apps
}

fn exe_name(proc_dir: &std::path::Path) -> Option<String> {
    let target = fs::read_link(proc_dir.join("exe")).ok()?;
    let raw = target.file_name()?.to_str()?;
    Some(normalize_exe_name(raw).to_string())
}

fn normalize_exe_name(raw: &str) -> &str {
    let trimmed = raw.strip_suffix(" (deleted)").unwrap_or(raw);
    if let Some(inner) = trimmed
        .strip_prefix('.')
        .and_then(|s| s.strip_suffix("-wrapped"))
    {
        if !inner.is_empty() {
            return inner;
        }
    }
    trimmed
}

fn parse_proc_status(content: &str) -> Option<(String, u64)> {
    let mut name: Option<&str> = None;
    let mut rss_kb: Option<u64> = None;

    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Name:") {
            name = Some(rest.trim());
        } else if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok());
        }
        if name.is_some() && rss_kb.is_some() {
            break;
        }
    }

    Some((name?.to_string(), rss_kb?))
}

pub fn format_kb(kb: u64) -> String {
    const GIB_KB: u64 = 1024 * 1024;
    const MIB_KB: u64 = 1024;

    if kb >= GIB_KB {
        format!("{:.1}G", kb as f64 / GIB_KB as f64)
    } else if kb >= MIB_KB {
        format!("{}M", (kb + MIB_KB / 2) / MIB_KB)
    } else {
        format!("{}K", kb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meminfo_ratio() {
        let sample = "\
MemTotal:       10000000 kB
MemFree:         1000000 kB
MemAvailable:    2000000 kB
";
        let ratio = parse_meminfo(sample).unwrap();
        assert!((ratio - 0.8).abs() < 1e-6);
    }

    #[test]
    fn parses_proc_status() {
        let status = "Name:\tfirefox\nState:\tS (sleeping)\nVmRSS:\t  524288 kB\n";
        let (name, rss) = parse_proc_status(status).unwrap();
        assert_eq!(name, "firefox");
        assert_eq!(rss, 524288);
    }

    #[test]
    fn formats_memory_units() {
        assert_eq!(format_kb(512), "512K");
        assert_eq!(format_kb(2048), "2M");
        assert_eq!(format_kb(2 * 1024 * 1024), "2.0G");
    }

    #[test]
    fn normalizes_exe_names() {
        assert_eq!(normalize_exe_name("firefox"), "firefox");
        assert_eq!(normalize_exe_name(".firefox-wrapped"), "firefox");
        assert_eq!(normalize_exe_name("firefox (deleted)"), "firefox");
    }
}
