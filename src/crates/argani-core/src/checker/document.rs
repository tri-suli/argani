//! An artifact read as CommonMark: code blocks, code spans, and HTML comments are told apart from
//! the text that the rules judge. Artifact content is untrusted, so neither reading it nor a rule
//! over it compares every part with every other; a sort or a map is the most that either costs.

use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

/// One line, without HTML comments.
pub(super) struct Line {
    /// From 1.
    pub(super) number: usize,
    pub(super) text: String,
    /// `text` without code spans.
    pub(super) prose: String,
    /// Part of a code block, fences included.
    pub(super) code: bool,
    /// The line held a comment and nothing else.
    comment_only: bool,
    heading: Option<HeadingLevel>,
}

impl Line {
    pub(super) fn blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The name of a `##` heading.
    pub(super) fn section_name(&self) -> Option<&str> {
        self.heading_name(HeadingLevel::H2, "## ")
    }

    /// The name of a `###` heading.
    pub(super) fn subsection_name(&self) -> Option<&str> {
        self.heading_name(HeadingLevel::H3, "### ")
    }

    fn heading_name(&self, level: HeadingLevel, marker: &str) -> Option<&str> {
        let name = self.text.strip_prefix(marker)?.trim();
        (self.heading == Some(level)).then_some(name)
    }
}

pub(super) struct CodeBlock {
    /// Line of the opening fence, or of the first line of an indented block.
    pub(super) line: usize,
    pub(super) content: String,
}

pub(super) struct Document {
    pub(super) lines: Vec<Line>,
    blocks: Vec<CodeBlock>,
}

impl Document {
    /// Reads `content`, accepting a byte order mark and CRLF line ends.
    pub(super) fn read(content: &str) -> Self {
        let source = content
            .strip_prefix('\u{feff}')
            .unwrap_or(content)
            .replace("\r\n", "\n");
        let mut code_ranges: Vec<Range<usize>> = Vec::new();
        let mut spans: Vec<Range<usize>> = Vec::new();
        let mut html: Vec<Range<usize>> = Vec::new();
        let mut headings: Vec<(usize, HeadingLevel)> = Vec::new();
        let mut blocks: Vec<(usize, String)> = Vec::new();
        let mut in_block = false;
        for (event, range) in Parser::new(&source).into_offset_iter() {
            match event {
                Event::Start(Tag::CodeBlock(_)) => {
                    in_block = true;
                    blocks.push((range.start, String::new()));
                    code_ranges.push(range);
                }
                Event::End(TagEnd::CodeBlock) => in_block = false,
                Event::Text(text) if in_block => blocks
                    .iter_mut()
                    .rev()
                    .take(1)
                    .for_each(|(_, content)| content.push_str(&text)),
                Event::Start(Tag::Heading { level, .. }) => headings.push((range.start, level)),
                Event::Code(_) => spans.push(range),
                Event::Start(Tag::HtmlBlock) => html.push(range),
                Event::InlineHtml(text) if text.starts_with("<!--") => html.push(range),
                _ => {}
            }
        }

        let mut code = vec![false; source.len()];
        for range in code_ranges.iter() {
            code[range.clone()].fill(true);
        }
        let comment = comments(&source, html);
        // Hidden from the prose: comments and code spans.
        let mut span = comment.clone();
        for range in spans {
            span[range].fill(true);
        }

        let mut lines = Vec::new();
        let mut start = 0;
        let mut headings = headings.into_iter().peekable();
        let mut code_ranges = code_ranges.into_iter().peekable();
        for raw in source.split_terminator('\n') {
            let end = start + raw.len();
            let kept = |hidden: &[bool]| -> String {
                if !hidden[start..end].contains(&true) {
                    return raw.to_owned();
                }
                raw.char_indices()
                    .filter(|(offset, _)| !hidden[start + offset])
                    .map(|(_, character)| character)
                    .collect()
            };
            let text = kept(&comment);
            let prose = kept(&span);
            let mut heading = None;
            while let Some((_, level)) = headings.next_if(|(at, _)| *at <= end) {
                heading = Some(level);
            }
            while code_ranges.next_if(|range| range.end <= start).is_some() {}
            let in_code = code_ranges
                .peek()
                .is_some_and(|range| range.start < end.max(start + 1));
            lines.push(Line {
                number: lines.len() + 1,
                comment_only: text.trim().is_empty() && !raw.trim().is_empty(),
                text,
                prose,
                code: in_code,
                heading,
            });
            start = end + 1;
        }

        let mut line = 1;
        let mut counted = 0;
        let blocks = blocks
            .into_iter()
            .map(|(at, content)| {
                line += source[counted..at].matches('\n').count();
                counted = at;
                CodeBlock { line, content }
            })
            .collect();
        Self { lines, blocks }
    }

    /// Lines before the first `##` heading, outside code blocks.
    pub(super) fn head(&self) -> impl Iterator<Item = &Line> {
        self.lines
            .iter()
            .take_while(|line| line.section_name().is_none())
            .filter(|line| !line.code)
    }

    /// Every `Key: value` of the head, as line number and trimmed value.
    pub(super) fn head_values<'a>(&'a self, key: &str) -> Vec<(usize, &'a str)> {
        self.head()
            .filter_map(|line| Some((line.number, field(&line.text, key)?)))
            .collect()
    }

    pub(super) fn has_section(&self, name: &str) -> bool {
        self.lines
            .iter()
            .any(|line| line.section_name() == Some(name))
    }

    /// The lines of every `## <name>` section, without the headings and the closing line.
    pub(super) fn section<'a>(&'a self, name: &str) -> Vec<&'a Line> {
        let mut inside = false;
        self.lines
            .iter()
            .filter(|line| match line.section_name() {
                Some(found) => {
                    inside = found == name;
                    false
                }
                None => inside && !line.text.starts_with("=== END OF "),
            })
            .collect()
    }

    /// Each `##` heading with the lines below it.
    pub(super) fn sections(&self) -> impl Iterator<Item = (&Line, &str, &[Line])> {
        let starts: Vec<(usize, &str)> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| Some((index, line.section_name()?)))
            .collect();
        let ends: Vec<usize> = starts.iter().skip(1).map(|(index, _)| *index).collect();
        starts
            .into_iter()
            .zip(ends.into_iter().chain([self.lines.len()]))
            .map(|((start, name), end)| (&self.lines[start], name, &self.lines[start + 1..end]))
    }

    /// The first line that is not only a comment.
    pub(super) fn first_line(&self) -> Option<&Line> {
        self.lines.iter().find(|line| !line.comment_only)
    }

    pub(super) fn last_line(&self) -> Option<&Line> {
        self.lines.iter().rev().find(|line| !line.blank())
    }

    /// The content of the first code block.
    pub(super) fn first_block(&self) -> Option<&str> {
        self.blocks.first().map(|block| block.content.as_str())
    }

    /// The code block that starts at the first non-blank line after line `number`.
    pub(super) fn block_after(&self, number: usize) -> Option<&CodeBlock> {
        let next = self
            .lines
            .get(number..)?
            .iter()
            .find(|line| !line.blank())?;
        let index = self
            .blocks
            .binary_search_by_key(&next.number, |block| block.line)
            .ok()?;
        self.blocks.get(index)
    }
}

/// The value of a `Key: value` line, trimmed.
pub(super) fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    Some(text.strip_prefix(key)?.strip_prefix(':')?.trim())
}

/// Marks the bytes of the comments inside the ranges that CommonMark reads as HTML.
fn comments(source: &str, html: Vec<Range<usize>>) -> Vec<bool> {
    let mut comment = vec![false; source.len()];
    for range in html {
        let block = &source[range.clone()];
        let mut from = 0;
        while let Some(found) = block[from..].find("<!--") {
            let start = from + found;
            // `<!-->` is a whole comment, so the end may share the dashes of the opening.
            from = block[start + 2..]
                .find("-->")
                .map_or(block.len(), |length| start + 2 + length + "-->".len());
            comment[range.start + start..range.start + from].fill(true);
        }
    }
    comment
}

#[cfg(test)]
mod tests {
    use pulldown_cmark::HeadingLevel;

    use super::{Document, field};
    use crate::checker::corpus::tests::read;

    #[test]
    fn reads_a_value_only_after_its_colon() {
        assert_eq!(field("Status:  draft ", "Status"), Some("draft"));
        assert_eq!(field("Status draft", "Status"), None);
    }

    fn texts(content: &str) -> Vec<String> {
        Document::read(content)
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[test]
    fn drops_comments_but_not_those_inside_code() {
        assert_eq!(
            texts("a <!-- b --> c\n`<!-- d -->`\n```\n<!-- e -->\n```\nf <!-- g\n<!-- h\ni"),
            [
                "a  c",
                "`<!-- d -->`",
                "```",
                "<!-- e -->",
                "```",
                "f <!-- g",
                "",
                ""
            ]
        );
    }

    #[test]
    fn marks_fenced_and_indented_code_and_keeps_its_content() {
        let document = Document::read("x\n\n~~~text\n## y\n```\n~~~\n\n    z\n## w\n");
        let code: Vec<bool> = document.lines.iter().map(|line| line.code).collect();
        assert_eq!(
            code,
            [false, false, true, true, true, true, false, true, false]
        );
        let contents: Vec<&str> = [1, 6]
            .iter()
            .filter_map(|after| document.block_after(*after))
            .map(|block| block.content.as_str())
            .collect();
        assert_eq!(contents, ["## y\n```\n", "z\n"]);
        assert!(document.has_section("w") && !document.has_section("y"));
        assert!(document.block_after(99).is_none() && document.block_after(9).is_none());
        assert!(document.block_after(0).is_none());
    }

    /// The heading levels and the contents of the code blocks, in their order in `html`.
    fn structure_of(html: &str) -> (Vec<HeadingLevel>, Vec<String>) {
        let levels = html
            .match_indices("<h")
            .filter_map(|(at, _)| html[at + 2..].split('>').next().map(str::parse::<usize>))
            .flatten()
            .map(|level| HeadingLevel::try_from(level).unwrap())
            .collect();
        let blocks = html
            .split("<pre><code")
            .skip(1)
            .map(|block| {
                let content = block.split_once('>').unwrap().1;
                let content = content.split_once("</code></pre>").unwrap().0;
                [
                    ("&lt;", "<"),
                    ("&gt;", ">"),
                    ("&quot;", "\""),
                    ("&amp;", "&"),
                ]
                .iter()
                .fold(content.to_owned(), |text, (from, to)| {
                    text.replace(from, to)
                })
            })
            .collect();
        (levels, blocks)
    }

    // req: FR-TEC-007 AC 2
    #[test]
    fn finds_the_headings_and_code_blocks_that_the_specification_names() {
        let fence = "`".repeat(32);
        for (name, examples) in [
            ("atx-headings", 18),
            ("setext-headings", 27),
            ("fenced-code-blocks", 29),
        ] {
            let bytes = read(&format!("commonmark-examples/{name}.txt"));
            // The specification writes a tab as an arrow.
            let content = String::from_utf8(bytes).unwrap().replace('→', "\t");
            let mut found = 0;
            for example in content.split(&format!("{fence} example\n")).skip(1) {
                let example = example.split_once(&fence).unwrap().0;
                let (markdown, html) = example.split_once("\n.\n").unwrap();
                let document = Document::read(&format!("{markdown}\n"));
                for line in &document.lines {
                    assert!(!line.code || line.heading.is_none(), "{name}: {markdown}");
                }
                for block in &document.blocks {
                    assert!(document.lines[block.line - 1].code, "{name}: {markdown}");
                }
                let headings = document.lines.iter().filter_map(|line| line.heading);
                let blocks = document.blocks.iter().map(|block| block.content.clone());
                assert_eq!(
                    (headings.collect(), blocks.collect()),
                    structure_of(html),
                    "{name}: {markdown}"
                );
                found += 1;
            }
            assert_eq!(found, examples, "{name}");
        }
    }

    // req: FR-ART-003
    #[test]
    fn accepts_a_byte_order_mark_and_crlf() {
        assert_eq!(texts("\u{feff}# A\r\nb\r\n"), ["# A", "b"]);
    }
}
