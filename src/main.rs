use std::collections::{BTreeMap, HashMap};
use zellij_tile::prelude::*;

/// Process memory info parsed from smem output
#[derive(Debug, Clone, Default)]
struct ProcessInfo {
    name: String,
    pss: u64,  // Proportional Set Size in KB
    rss: u64,  // Resident Set Size in KB
    count: u32, // Number of processes
}

/// Aggregated category for display
#[derive(Debug, Clone, Default)]
struct MemoryCategory {
    name: String,
    pss_kb: u64,
    rss_kb: u64,
    process_count: u32,
}

#[derive(Default)]
struct State {
    categories: Vec<MemoryCategory>,
    total_pss: u64,
    total_rss: u64,
    total_processes: u32,
    last_error: Option<String>,
    loading: bool,
    refresh_interval: u64,
}

register_plugin!(State);

impl ZellijPlugin for State {
    fn load(&mut self, configuration: BTreeMap<String, String>) {
        // Parse refresh interval from config (default 5 seconds)
        self.refresh_interval = configuration
            .get("refresh_interval")
            .and_then(|s| s.parse().ok())
            .unwrap_or(5);

        self.loading = true;

        // Request permission to run commands
        request_permission(&[PermissionType::RunCommands]);
        subscribe(&[
            EventType::PermissionRequestResult,
            EventType::RunCommandResult,
            EventType::Timer,
            EventType::Key,
        ]);
    }

    fn update(&mut self, event: Event) -> bool {
        match event {
            Event::PermissionRequestResult(status) => {
                match status {
                    PermissionStatus::Granted => {
                        // Run smem command
                        self.run_smem();
                        // Set up timer for periodic refresh
                        set_timeout(self.refresh_interval as f64);
                    }
                    PermissionStatus::Denied => {
                        self.last_error = Some("Permission denied to run commands".to_string());
                        self.loading = false;
                    }
                }
                true
            }
            Event::Timer(_) => {
                self.run_smem();
                set_timeout(self.refresh_interval as f64);
                false // Don't render yet, wait for command result
            }
            Event::RunCommandResult(exit_code, stdout, stderr, _context) => {
                self.loading = false;
                if exit_code == Some(0) {
                    self.parse_smem_output(&String::from_utf8_lossy(&stdout));
                    self.last_error = None;
                } else {
                    let err = String::from_utf8_lossy(&stderr);
                    self.last_error = Some(format!("smem error ({:?}): {}", exit_code, err));
                }
                true
            }
            Event::Key(key) => {
                match key.bare_key {
                    BareKey::Char('q') | BareKey::Esc => {
                        hide_self();
                    }
                    BareKey::Char('r') => {
                        self.loading = true;
                        self.run_smem();
                    }
                    _ => {}
                }
                true
            }
            _ => false,
        }
    }

    fn render(&mut self, _rows: usize, cols: usize) {
        // Header
        let title = "Memory Usage Monitor (smem)";
        let help = "[q/Esc] Close  [r] Refresh";
        
        // Clear and draw border
        println!("\x1b[2J\x1b[H"); // Clear screen, cursor to home
        
        // Title bar
        let title_padding = (cols.saturating_sub(title.len())) / 2;
        println!(
            "\x1b[1;44;97m{}{}{}\x1b[0m",
            " ".repeat(title_padding),
            title,
            " ".repeat(cols.saturating_sub(title_padding + title.len()))
        );
        println!();

        if self.loading {
            println!("  \x1b[33mLoading...\x1b[0m");
            return;
        }

        if let Some(ref error) = self.last_error {
            println!("  \x1b[31mError: {}\x1b[0m", error);
            println!();
            println!("  Make sure 'smem' is installed: apt install smem");
            return;
        }

        // Table header
        let col_name = 35;
        let col_num = 12;
        
        println!(
            "  \x1b[1;4m{:<width_name$} {:>width_num$} {:>width_num$} {:>8}\x1b[0m",
            "Category",
            "PSS",
            "RSS", 
            "Procs",
            width_name = col_name,
            width_num = col_num
        );

        // Table rows
        for (i, cat) in self.categories.iter().enumerate() {
            let pss_str = format_bytes(cat.pss_kb * 1024);
            let rss_str = format_bytes(cat.rss_kb * 1024);
            
            // Alternate row colors
            let color = if i % 2 == 0 { "\x1b[0m" } else { "\x1b[48;5;236m" };
            
            // Color code by size (red for large, yellow for medium, green for small)
            let size_color = if cat.pss_kb > 500_000 {
                "\x1b[91m" // Red for > 500MB
            } else if cat.pss_kb > 100_000 {
                "\x1b[93m" // Yellow for > 100MB
            } else {
                "\x1b[92m" // Green for small
            };

            println!(
                "  {}{:<width_name$} {}{:>width_num$}\x1b[0m{} {:>width_num$} {:>8}\x1b[0m",
                color,
                truncate_string(&cat.name, col_name),
                size_color,
                pss_str,
                color,
                rss_str,
                cat.process_count,
                width_name = col_name,
                width_num = col_num
            );
        }

        // Separator
        println!("  {}", "-".repeat(col_name + col_num * 2 + 12));

        // Total row
        let total_pss = format_bytes(self.total_pss * 1024);
        let total_rss = format_bytes(self.total_rss * 1024);
        println!(
            "  \x1b[1m{:<width_name$} {:>width_num$} {:>width_num$} {:>8}\x1b[0m",
            "TOTAL",
            total_pss,
            total_rss,
            self.total_processes,
            width_name = col_name,
            width_num = col_num
        );

        // Footer
        println!();
        let refresh_msg = format!("Auto-refresh: {}s", self.refresh_interval);
        println!("  \x1b[90m{:<30} {}\x1b[0m", help, refresh_msg);
    }
}

impl State {
    fn run_smem(&mut self) {
        // Run smem with PSS sorting, show totals
        run_command(
            &["smem", "-t", "-k", "-c", "pid name pss rss"],
            BTreeMap::new(),
        );
    }

    fn parse_smem_output(&mut self, output: &str) {
        let mut process_map: HashMap<String, ProcessInfo> = HashMap::new();
        let mut total_pss: u64 = 0;
        let mut total_rss: u64 = 0;
        let mut total_count: u32 = 0;

        for line in output.lines().skip(1) {
            // Skip header
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 4 {
                continue;
            }

            // Check for total line
            if parts[0] == "---" || line.contains("----") {
                continue;
            }

            // Parse: PID NAME PSS RSS
            let name = categorize_process(parts[1]);
            let pss = parse_size(parts[2]);
            let rss = parse_size(parts[3]);

            if pss == 0 && rss == 0 {
                continue;
            }

            let entry = process_map.entry(name.clone()).or_insert(ProcessInfo {
                name,
                pss: 0,
                rss: 0,
                count: 0,
            });

            entry.pss += pss;
            entry.rss += rss;
            entry.count += 1;

            total_pss += pss;
            total_rss += rss;
            total_count += 1;
        }

        // Convert to sorted categories
        let mut categories: Vec<MemoryCategory> = process_map
            .into_iter()
            .map(|(_, info)| MemoryCategory {
                name: info.name,
                pss_kb: info.pss,
                rss_kb: info.rss,
                process_count: info.count,
            })
            .collect();

        // Sort by PSS descending
        categories.sort_by(|a, b| b.pss_kb.cmp(&a.pss_kb));

        // Keep top entries, aggregate rest into "Other"
        let max_entries = 15;
        if categories.len() > max_entries {
            let (top, rest) = categories.split_at(max_entries - 1);
            let other = MemoryCategory {
                name: "Other (aggregated)".to_string(),
                pss_kb: rest.iter().map(|c| c.pss_kb).sum(),
                rss_kb: rest.iter().map(|c| c.rss_kb).sum(),
                process_count: rest.iter().map(|c| c.process_count).sum(),
            };
            categories = top.to_vec();
            categories.push(other);
        }

        self.categories = categories;
        self.total_pss = total_pss;
        self.total_rss = total_rss;
        self.total_processes = total_count;
    }
}

/// Categorize process names into meaningful groups
fn categorize_process(name: &str) -> String {
    let name_lower = name.to_lowercase();

    // OpenCode / AI tools
    if name_lower.contains("opencode") {
        return "OpenCode".to_string();
    }

    // Node.js / npm processes
    if name_lower.contains("node") || name_lower.contains("npm") || name_lower.contains("npx") {
        if name_lower.contains("code-server") {
            return "VS Code Server".to_string();
        }
        if name_lower.contains("playwright") {
            return "Playwright".to_string();
        }
        if name_lower.contains("mcp") {
            return "MCP Servers".to_string();
        }
        return "Node.js".to_string();
    }

    // Python processes
    if name_lower.contains("python") || name_lower.contains("uv") {
        return "Python".to_string();
    }

    // Zellij
    if name_lower.contains("zellij") {
        return "Zellij".to_string();
    }

    // Code server
    if name_lower.contains("code-server") {
        return "VS Code Server".to_string();
    }

    // Rust tooling
    if name_lower.contains("cargo") || name_lower.contains("rustc") || name_lower.contains("rust-analyzer") {
        return "Rust Toolchain".to_string();
    }

    // Shell processes
    if name_lower == "bash" || name_lower == "sh" || name_lower == "zsh" || name_lower == "fish" {
        return "Shell".to_string();
    }

    // System processes
    if name_lower.contains("systemd") || name_lower.contains("dbus") || name_lower.contains("polkit") {
        return "System Services".to_string();
    }

    // Git
    if name_lower.contains("git") {
        return "Git".to_string();
    }

    // Return as-is if no category matches
    name.to_string()
}

/// Parse size string like "123.4M" or "1.2G" to KB
fn parse_size(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() || s == "0" {
        return 0;
    }

    let (num_str, suffix) = if s.ends_with('K') || s.ends_with('k') {
        (&s[..s.len() - 1], 'K')
    } else if s.ends_with('M') || s.ends_with('m') {
        (&s[..s.len() - 1], 'M')
    } else if s.ends_with('G') || s.ends_with('g') {
        (&s[..s.len() - 1], 'G')
    } else if s.ends_with('T') || s.ends_with('t') {
        (&s[..s.len() - 1], 'T')
    } else {
        // Assume KB if no suffix
        (s, 'K')
    };

    let num: f64 = num_str.parse().unwrap_or(0.0);

    match suffix {
        'K' => num as u64,
        'M' => (num * 1024.0) as u64,
        'G' => (num * 1024.0 * 1024.0) as u64,
        'T' => (num * 1024.0 * 1024.0 * 1024.0) as u64,
        _ => num as u64,
    }
}

/// Format bytes to human readable string
fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

/// Truncate string to max length with ellipsis
fn truncate_string(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len.saturating_sub(3)])
    }
}
