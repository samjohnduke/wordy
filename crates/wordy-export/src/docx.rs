//! Standard manuscript format as .docx: 12pt serif, double spaced, one inch
//! margins, chapter headings a third of the way down a fresh page, `#`
//! between scenes, author / title / page in the header.

use std::io::Cursor;

use anyhow::Result;
use docx_rs::*;
use wordy_doc::{Block, Marks, Paragraph as DocParagraph};

use crate::compile::Compiled;

const MANUSCRIPT_SEPARATOR: &str = "#";
const FONT: &str = "Times New Roman";
/// Half-points.
const SIZE: usize = 24;
/// 240ths of a line: 480 = double.
const DOUBLE: i32 = 480;
const INCH: i32 = 1440;

pub fn render(c: &Compiled) -> Result<Vec<u8>> {
    let separator = c.separator_or(MANUSCRIPT_SEPARATOR);
    let mut docx = Docx::new()
        .default_fonts(RunFonts::new().ascii(FONT).hi_ansi(FONT).cs(FONT))
        .default_size(SIZE)
        .default_line_spacing(LineSpacing::new().line(DOUBLE).line_rule(LineSpacingType::Auto))
        .page_size(12240, 15840)
        .page_margin(
            PageMargin::new()
                .top(INCH)
                .bottom(INCH)
                .left(INCH)
                .right(INCH)
                .header(720)
                .footer(720),
        )
        .add_style(
            Style::new("ChapterTitle", StyleType::Paragraph)
                .name("Chapter Title")
                .based_on("Normal")
                .align(AlignmentType::Center)
                .outline_lvl(0)
                .bold(),
        )
        .header(header(c));

    // Title page.
    for _ in 0..6 {
        docx = docx.add_paragraph(Paragraph::new());
    }
    docx = docx.add_paragraph(centered(&c.title.to_uppercase(), true));
    if !c.author.is_empty() {
        docx = docx
            .add_paragraph(centered("by", false))
            .add_paragraph(centered(&c.author, false));
    }
    docx = docx
        .add_paragraph(Paragraph::new())
        .add_paragraph(centered(&format!("About {} words", round_words(c.word_count())), false));

    for chapter in &c.chapters {
        // Chapter title about a third of the way down a fresh page. Empty
        // paragraphs rather than space-before: Word and LibreOffice both drop
        // space-before at the top of a page.
        docx = docx.add_paragraph(Paragraph::new().page_break_before(true));
        for _ in 0..3 {
            docx = docx.add_paragraph(Paragraph::new());
        }
        if let Some(title) = chapter.heading() {
            docx = docx.add_paragraph(
                Paragraph::new()
                    .style("ChapterTitle")
                    .keep_next(true)
                    .line_spacing(
                        LineSpacing::new()
                            .after(DOUBLE as u32)
                            .line(DOUBLE)
                            .line_rule(LineSpacingType::Auto),
                    )
                    .add_run(Run::new().add_text(title).bold()),
            );
        }
        for (i, scene) in chapter.scenes.iter().enumerate() {
            if let Some(title) = c.scene_heading(chapter, scene) {
                docx = docx.add_paragraph(centered(title, true).keep_next(true));
            } else if i > 0 {
                docx = docx.add_paragraph(centered(separator, false));
            }
            for p in &scene.paragraphs {
                docx = docx.add_paragraph(body_paragraph(p, separator));
            }
        }
    }

    let mut buf = Cursor::new(Vec::new());
    docx.build().pack(&mut buf)?;
    Ok(buf.into_inner())
}

fn header(c: &Compiled) -> Header {
    let mut lead = String::new();
    if !c.author.is_empty() {
        lead.push_str(&surname(&c.author));
        lead.push_str(" / ");
    }
    lead.push_str(&short_title(&c.title));
    lead.push_str(" / ");
    Header::new().add_paragraph(
        Paragraph::new()
            .align(AlignmentType::Right)
            .line_spacing(LineSpacing::new().line(240).line_rule(LineSpacingType::Auto))
            .add_run(Run::new().add_text(lead))
            .add_run(
                Run::new()
                    .add_field_char(FieldCharType::Begin, false)
                    .add_instr_text(InstrText::PAGE(InstrPAGE::new()))
                    .add_field_char(FieldCharType::Separate, false)
                    .add_text("1")
                    .add_field_char(FieldCharType::End, false),
            ),
    )
}

/// The name an editor files the manuscript under. "Le Guin, Ursula K." says it
/// outright; otherwise it is the last word, with any particles before it.
fn surname(author: &str) -> String {
    let parts: Vec<Vec<&str>> = author
        .split(',')
        .map(|part| {
            let mut words: Vec<&str> = part.split_whitespace().collect();
            while words.last().is_some_and(|w| is_suffix(w)) {
                words.pop();
            }
            words
        })
        .filter(|words| !words.is_empty())
        .collect();
    let Some(name) = parts.first() else {
        return author.trim().to_string();
    };
    if parts.len() > 1 {
        return name.join(" ");
    }
    let mut start = name.len() - 1;
    // The first word is a given name even when it looks like a particle, as in
    // "Van Morrison".
    while start > 1 && is_particle(name[start - 1]) {
        start -= 1;
    }
    name[start..].join(" ")
}

fn is_suffix(word: &str) -> bool {
    let word = word.trim_end_matches('.').to_lowercase();
    matches!(word.as_str(), "jr" | "sr" | "ii" | "iii" | "iv")
}

fn is_particle(word: &str) -> bool {
    // Capitalised, these are more often given names: "Al", "Ben".
    if matches!(word, "al" | "el" | "ben" | "bin" | "ibn") {
        return true;
    }
    let word = word.trim_end_matches('.').to_lowercase();
    matches!(
        word.as_str(),
        "da" | "de"
            | "del"
            | "della"
            | "den"
            | "der"
            | "di"
            | "dos"
            | "du"
            | "la"
            | "le"
            | "st"
            | "ter"
            | "van"
            | "von"
    )
}

fn short_title(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.len() <= 3 {
        title.to_uppercase()
    } else {
        words[..3].join(" ").to_uppercase()
    }
}

fn round_words(n: usize) -> usize {
    if n < 1000 {
        (n + 50) / 100 * 100
    } else {
        (n + 250) / 500 * 500
    }
}

fn centered(text: &str, bold: bool) -> Paragraph {
    let mut run = Run::new().add_text(text);
    if bold {
        run = run.bold();
    }
    Paragraph::new().align(AlignmentType::Center).add_run(run)
}

fn body_paragraph(p: &DocParagraph, separator: &str) -> Paragraph {
    let mut para = Paragraph::new();
    match p.block {
        Block::Break => return centered(separator, false),
        Block::Paragraph => {
            para = para.indent(None, Some(SpecialIndentType::FirstLine(INCH / 2)), None, None);
        }
        Block::Quote => {
            para = para.indent(Some(INCH / 2), None, Some(INCH / 2), None);
        }
        Block::H1 => para = para.align(AlignmentType::Center).keep_next(true),
        Block::H2 | Block::H3 => para = para.keep_next(true),
    }
    for run in &p.runs {
        let mut marks = run.marks.clone();
        match p.block {
            Block::H1 | Block::H2 => marks.bold = true,
            Block::H3 => marks.italic = true,
            _ => {}
        }
        para = para.add_run(styled_run(&run.text, &marks));
    }
    para
}

fn styled_run(text: &str, m: &Marks) -> Run {
    let mut run = Run::new().add_text(text);
    if m.bold {
        run = run.bold();
    }
    if m.italic {
        run = run.italic();
    }
    if m.underline {
        run = run.underline("single");
    }
    if m.strike {
        run = run.strike();
    }
    if m.smallcaps {
        run.run_property = run.run_property.caps();
    }
    run
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::compile::{Chapter, Scene};
    use wordy_doc::Run as DocRun;

    pub(crate) fn sample() -> Compiled {
        let para = |text: &str, block: Block| DocParagraph {
            block,
            runs: vec![
                DocRun {
                    text: text.to_string(),
                    marks: Marks::default(),
                },
                DocRun {
                    text: " loud".to_string(),
                    marks: Marks {
                        bold: true,
                        italic: true,
                        ..Default::default()
                    },
                },
            ],
            text: format!("{text} loud"),
            start_cp: 0,
            len_cp: 0,
            terminated: true,
        };
        Compiled {
            title: "The Lighthouse & the Sea".into(),
            author: "Ada Example".into(),
            scene_titles: false,
            separator: None,
            chapters: vec![
                Chapter {
                    title: "One".into(),
                    scenes: vec![
                        Scene {
                            title: "Dawn".into(),
                            paragraphs: vec![para("Hello <world>", Block::Paragraph), para("Quoted", Block::Quote)],
                        },
                        Scene {
                            title: "Dusk".into(),
                            paragraphs: vec![para("Again", Block::Paragraph)],
                        },
                    ],
                },
                Chapter {
                    title: "Two".into(),
                    scenes: vec![Scene {
                        title: "End".into(),
                        paragraphs: vec![para("Fin", Block::H1)],
                    }],
                },
            ],
        }
    }

    pub(crate) fn document_xml(c: &Compiled) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(render(c).unwrap())).unwrap();
        let mut doc = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
        doc
    }

    #[test]
    fn scenes_are_separated_by_a_hash_unless_the_author_chose() {
        let mut c = sample();
        assert!(document_xml(&c).contains(">#</w:t>"));
        c.separator = Some("~".into());
        let doc = document_xml(&c);
        assert!(doc.contains(">~</w:t>") && !doc.contains(">#</w:t>"));
    }

    #[test]
    fn surnames_for_the_running_header() {
        for (author, expected) in [
            ("Ada Example", "Example"),
            ("Ursula K. Le Guin", "Le Guin"),
            ("Le Guin, Ursula K.", "Le Guin"),
            ("Vincent van Gogh", "van Gogh"),
            ("Juana de la Cruz", "de la Cruz"),
            ("Oliver St. John", "St. John"),
            ("Martin Luther King, Jr.", "King"),
            ("Martin Luther King Jr.", "King"),
            ("King Jr., Martin Luther", "King"),
            ("Oscar de la Renta III", "de la Renta"),
            ("Van Morrison", "Morrison"),
            ("Weird Al Yankovic", "Yankovic"),
            ("  Homer ", "Homer"),
            ("Jr.", "Jr."),
        ] {
            assert_eq!(surname(author), expected, "{author}");
        }
    }

    #[test]
    fn docx_is_a_zip_with_document_xml() {
        let bytes = render(&sample()).unwrap();
        assert_eq!(&bytes[..2], b"PK");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.iter().any(|n| n == "word/document.xml"), "{names:?}");
        let mut doc = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
        assert!(doc.contains("Hello &lt;world&gt;"));
        assert!(doc.contains("<w:b />") || doc.contains("<w:b/>"));
        assert!(doc.contains("THE LIGHTHOUSE &amp; THE SEA"));
    }
}
