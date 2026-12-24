//! What changed between two texts, for a tool that gives the texts and not a diff.

/// The diff of an added or removed file, from its content.
pub(super) fn whole(content: &str, sign: char) -> String {
    let lines = content.lines().count();
    if lines == 0 {
        return String::new();
    }
    let range = if sign == '+' {
        format!("-0,0 +1,{lines}")
    } else {
        format!("-1,{lines} +0,0")
    };
    let body: String = content
        .lines()
        .map(|line| format!("{sign}{line}\n"))
        .collect();
    format!("@@ {range} @@\n{body}")
}
