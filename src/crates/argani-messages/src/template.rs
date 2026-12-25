/// Splits a catalog text into `(literal, placeholder that follows it)` pairs.
/// `{{` and `}}` are literal braces.
pub(crate) fn segments(template: &str) -> Result<Vec<(&str, Option<&str>)>, String> {
    let mut segments = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find(['{', '}']) {
        let (literal, tail) = rest.split_at(start);
        if tail.starts_with("{{") || tail.starts_with("}}") {
            // Keep one of the two braces as part of the literal.
            segments.push((&rest[..=start], None));
            rest = &tail[2..];
            continue;
        }
        let (name, after) = tail
            .strip_prefix('{')
            .and_then(|open| open.split_once('}'))
            .filter(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .ok_or_else(|| format!("malformed placeholder or unpaired brace in \"{template}\""))?;
        segments.push((literal, Some(name)));
        rest = after;
    }
    segments.push((rest, None));
    Ok(segments)
}
