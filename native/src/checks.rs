//! Display-only summaries of familiar test tools. Never infer a passing suite from an exit code.
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

pub struct Check {
    pub command: String,
    pub label: String,
    pub failed: bool,
    pub skipped: bool,
    pub snapshot: Option<(String, &'static str)>,
}

#[derive(Default)]
struct Counts {
    passed: usize,
    failed: usize,
    skipped: usize,
}

impl Check {
    pub fn start(command: &str) -> Option<Self> {
        // Require a runner in command position, not a word in a description, path or printed example.
        static RUNNER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"^(?:[\w.-]+=\S+\s+)*(?:(?:uv run|poetry run|npx|env)\s+(?:--[\w-]+\s+)*)?",
                r"(?:\S*/)?(?:python[\d.]*\s+-m\s+)?(?:pytest|unittest|cargo\s+(?:\+\S+\s+)?test|",
                r"go\s+test|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?test(?:[:.-]\S+)?|node\s+--test|",
                r"vitest|jest|mvn(?:w)?\s+(?:-\S+\s+)*test|gradle(?:w)?\s+test)(?:\s|$)"
            ))
            .unwrap()
        });
        command
            .split(['\n', ';', '&', '|'])
            .any(|s| RUNNER.is_match(s.trim()))
            .then(|| Self {
                command: command.to_owned(),
                label: "正在测试".into(),
                failed: false,
                skipped: false,
                snapshot: None,
            })
    }

    pub fn bind(&mut self, record: &Value) {
        let Some(key) = record["id"].as_str() else { return };
        if key.len() != 32
            || !key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || record["digest"] != format!("{:x}", Sha256::digest(&self.command))
        {
            return;
        }
        let warning = match record["state"].as_str() {
            Some("later") => "测试后又有修改",
            Some("during") => "测试前后文件不同",
            Some("same") => "",
            _ => "未确认轮末版本",
        };
        self.snapshot = Some((key.to_owned(), warning));
    }

    pub fn finish(&mut self, output: &str, ok: Option<bool>) {
        static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*[a-zA-Z]").unwrap());
        let output = ANSI.replace_all(output, "");
        let counts = Counts::read(&output);
        let mut parts = Vec::new();
        self.failed = ok == Some(false) || counts.failed > 0;
        self.skipped = counts.skipped > 0;
        if counts.passed > 0 {
            parts.push(format!("{} 通过", counts.passed));
        }
        if counts.failed > 0 {
            parts.push(format!("{} 失败", counts.failed));
        }
        if self.skipped {
            parts.push(format!("{} 跳过", counts.skipped));
        }
        if ok.is_none() {
            parts.push("已中断或结果不完整".into());
        } else if ok == Some(false) && counts.failed == 0 {
            parts.push("测试命令失败".into());
        } else if parts.is_empty() {
            parts.push(
                if output.contains("no tests ran") || output.contains("running 0 tests") {
                    "未运行测试".into()
                } else {
                    "命令已结束，未识别到测试统计".into()
                },
            );
        }
        self.label = parts.join("  ·  ");
    }
}

impl Counts {
    fn read(output: &str) -> Self {
        static SUMMARY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"^(?:test result: (?:ok|FAILED)\. |Tests:\s*|Tests\s+|",
                r"\d+ (?:passed|skipped|failed|errors?|warnings?|xfailed|xpassed|deselected)",
                r"(?:, \d+ [\w-]+)* in [\d.]+s)"
            ))
            .unwrap()
        });
        static COUNTS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\b(\d+) (passed|failed|errors?|skipped|ignored|xfailed|pending|todo)\b").unwrap()
        });
        static NODE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:#|ℹ)\s+(pass|fail|skipped|todo)\s+(\d+)$").unwrap());
        static MAVEN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(?:\[\w+\] )?Tests run: (\d+), Failures: (\d+), Errors: (\d+), Skipped: (\d+)$").unwrap()
        });
        static UNIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Ran (\d+) tests? in [\d.]+s$").unwrap());
        static UNIT_DETAIL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(failures|errors|unexpected successes|skipped|expected failures)=(\d+)").unwrap()
        });
        let mut unittest = None;
        let mut counts = Self::default();
        for line in output.lines() {
            let line = line.trim_matches(['=', ' ', '\t']);
            if let Some(item) = MAVEN.captures(line) {
                let n = |i: usize| item[i].parse::<usize>().unwrap_or_default();
                counts.suite(n(1), n(2).saturating_add(n(3)), n(4));
            } else if let Some(item) = UNIT.captures(line) {
                unittest = item[1].parse::<usize>().ok();
            } else if (line == "OK" || line.starts_with("FAILED (") || line.starts_with("OK ("))
                && let Some(total) = unittest.take()
            {
                let mut suite = Self::default();
                for pair in UNIT_DETAIL.captures_iter(line) {
                    suite.add(&pair[1], &pair[2]);
                }
                counts.suite(total, suite.failed, suite.skipped);
            } else if SUMMARY.is_match(line) {
                for item in COUNTS.captures_iter(line) {
                    counts.add(&item[2], &item[1]);
                }
            } else if let Some(item) = NODE.captures(line) {
                counts.add(&item[1], &item[2]);
            }
        }
        counts
    }
    fn suite(&mut self, total: usize, failed: usize, skipped: usize) {
        self.passed = self
            .passed
            .saturating_add(total.saturating_sub(failed).saturating_sub(skipped));
        self.failed = self.failed.saturating_add(failed);
        self.skipped = self.skipped.saturating_add(skipped);
    }

    fn add(&mut self, status: &str, number: &str) {
        let dest = match status {
            "passed" | "pass" => &mut self.passed,
            "failed" | "fail" | "error" | "errors" | "failures" | "unexpected successes" => &mut self.failed,
            _ => &mut self.skipped,
        };
        *dest = dest.saturating_add(number.parse().unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_real_runner_summaries_contribute_counts() {
        for cmd in [
            "cat test.log",
            "echo 'pytest -q'",
            "git show cargo test",
            "rg 'npm test'",
        ] {
            assert!(Check::start(cmd).is_none());
        }
        let mut check = Check::start("uv run --no-sync python -m pytest -q").unwrap();
        check.finish(
            "quoted output: 900 passed\n2 failed, 4 passed, 1 skipped, 2 warnings in 2.32s",
            Some(false),
        );
        assert!(check.failed && check.skipped);
        assert_eq!(check.label, "4 通过  ·  2 失败  ·  1 跳过");
        check.finish("Finished building", Some(true));
        assert!(!check.failed && !check.label.contains("通过"));
        check.finish("1 passed in 0.2s", Some(false));
        assert!(check.failed && check.label.contains("命令失败"));
        check.finish("2 passed in 2.5s", None);
        assert!(check.label.contains("不完整"));
    }

    #[test]
    fn count_each_suite_once_even_if_the_runner_repeats_its_failures() {
        let mut check = Check::start("cd desktop && npm run test:updates").unwrap();
        check.finish(
            "ℹ pass 22\nℹ fail 0\nℹ skipped 0\n# pass 20\n# fail 0\n# skipped 2",
            Some(true),
        );
        assert_eq!(check.label, "42 通过  ·  2 跳过");
        let mut check = Check::start("mvn -q test").unwrap();
        check.finish(
            "[INFO] Tests run: 2, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.2 s - in Alpha\n\
                      [ERROR] Tests run: 7, Failures: 1, Errors: 1, Skipped: 2",
            Some(false),
        );
        assert_eq!(check.label, "3 通过  ·  2 失败  ·  2 跳过");
        let mut check = Check::start("python -m unittest discover").unwrap();
        check.finish(
            "Ran 12 tests in 0.024s\n\nFAILED (failures=1, errors=2, skipped=4)",
            Some(false),
        );
        assert_eq!(check.label, "5 通过  ·  3 失败  ·  4 跳过");
    }
}
