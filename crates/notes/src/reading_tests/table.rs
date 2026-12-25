use crate::render::OPTIONS;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

#[test]
fn table_edits_are_read_as_meant() {
    #[derive(serde::Deserialize)]
    struct Edit {
        after: String,
        cells: Vec<Vec<String>>,
    }

    let edits: Vec<Edit> =
        serde_json::from_str(include_str!("../../tests/fixtures/table-edits.json"))
            .expect("table edits");
    for edit in edits {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut cell = String::new();
        let mut inside = false;
        for event in Parser::new_ext(&edit.after, OPTIONS) {
            match event {
                Event::Start(Tag::TableCell) => inside = true,
                Event::Text(text) | Event::Code(text) if inside => cell.push_str(&text),
                Event::End(TagEnd::TableCell) => {
                    inside = false;
                    row.push(std::mem::take(&mut cell));
                }
                Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                    rows.push(std::mem::take(&mut row));
                }
                _ => {}
            }
        }
        assert_eq!(rows, edit.cells);
    }
}
