//! The table of the guide that compares a terminal with a conversation says what the tools say.

use crate::adapter::*;

const GUIDE: &str = include_str!("../../../../../docs/guide.md");

/// What each row is about. No item tells of the model and the effort: every tool here has both.
const ROWS: [(&str, Option<SupportItem>); 9] = [
    ("승인", Some(SupportItem::Approval)),
    ("질문", Some(SupportItem::Question)),
    ("개입", Some(SupportItem::Steer)),
    ("중단", Some(SupportItem::Interrupt)),
    ("모델과 추론", None),
    ("압축", Some(SupportItem::Compact)),
    ("명령 목록", Some(SupportItem::Commands)),
    ("배경 작업", Some(SupportItem::Work)),
    ("지난 대화 열기", Some(SupportItem::Resume)),
];

fn family(name: &str) -> Family {
    match name {
        "Codex" => Family::Codex,
        "Claude Code" => Family::Claude,
        "OpenCode" => Family::OpenCode,
        "Antigravity" => Family::Antigravity,
        "Pi" => Family::Pi,
        "omp" => Family::Omp,
        _ => panic!("no such tool: {name}"),
    }
}

#[test]
fn the_guide_compares_what_the_tools_support() {
    let mut table = GUIDE
        .lines()
        .skip_while(|line| !line.starts_with("| 하는 일 |"))
        .take_while(|line| line.starts_with('|'))
        .map(|line| line.trim_matches('|').split('|').map(str::trim));
    let head: Vec<_> = table.next().expect("the table").collect();
    let rows: Vec<Vec<_>> = table.skip(1).map(Iterator::collect).collect();
    let named: Vec<_> = rows.iter().map(|row| row[0]).collect();
    assert_eq!(named, ROWS.map(|(name, _)| name));

    let mut tools = Vec::new();
    for (column, name) in head.iter().enumerate() {
        let Some(name) = name.strip_suffix(" 대화") else {
            continue;
        };
        tools.push(name);
        let support = tool(family(name)).support();
        for (row, (item, about)) in rows.iter().zip(ROWS) {
            let has = about.map_or(Support::Yes, |about| {
                support
                    .iter()
                    .find(|(item, _)| *item == about)
                    .expect("item")
                    .1
            });
            let word = match has {
                Support::Yes => "된다",
                Support::No => "안 된다",
                Support::Unknown => "확인하지 않았다",
            };
            let cell = row[column];
            let said = cell.split('.').next();
            assert_eq!(said, Some(word), "{name}, {item}: {cell}");
        }
    }
    assert!(tools.contains(&"Pi") && tools.contains(&"omp"), "{tools:?}");
}
