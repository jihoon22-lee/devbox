//! Fit the sanitized HTML and diagram sources within their shared JSON budget.
use super::{OverBudget, Until, escaped_len};

const PREFIX: &str = r#"<div class="mermaid-block" data-idx=""#;
const REASON: &str = r#" data-reason="budget""#;

/// Exact placeholders only. Sanitizing the document can remove a placeholder,
/// and the same markup may have appeared in the original HTML.
fn placeholder(rest: &str) -> Option<(usize, usize)> {
    let (digits, tail) = rest.split_once('"')?;
    if !tail.starts_with("></div>")
        || digits.starts_with('+')
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    Some((digits.parse().ok()?, digits.len() + 1))
}

pub(super) fn fit(
    html: String,
    sources: &mut [String],
    limit: usize,
    until: Until,
) -> Result<String, OverBudget> {
    // Reserve quotes and a separator even for each empty source.
    let minimum = escaped_len(&html) + sources.len() * 3;
    if minimum > limit {
        return Err(OverBudget);
    }
    let mut size = minimum + sources.iter().map(|s| escaped_len(s)).sum::<usize>();
    until.check()?;
    if size <= limit {
        return Ok(html);
    }

    // Record the first match for each index in document order. Even if every
    // diagram is too large, scan the HTML and assemble the result only once.
    let mut seen = vec![false; sources.len()];
    let mut offsets = Vec::new();
    for (start, _) in until.paced(html.match_indices(PREFIX)) {
        let at = start + PREFIX.len();
        if let Some((index, width)) = placeholder(&html[at..])
            && index < sources.len()
            && !seen[index]
        {
            seen[index] = true;
            offsets.push((at + width, index));
        }
    }
    until.check()?;
    let extra = escaped_len(REASON);
    let mut first = sources.len();
    let mut changes = 0;
    while size > limit {
        until.check()?;
        first = first.checked_sub(1).ok_or(OverBudget)?;
        size -= escaped_len(&sources[first]);
        sources[first] = String::new();
        if seen[first] {
            size += extra;
            changes += 1;
        }
    }
    let mut out = String::with_capacity(html.len() + changes * REASON.len());
    let mut from = 0;
    for (at, index) in until.paced(offsets.into_iter()) {
        if index >= first {
            out.push_str(&html[from..at]);
            out.push_str(REASON);
            from = at;
        }
    }
    out.push_str(&html[from..]);
    until.check()?;
    Ok(out)
}
