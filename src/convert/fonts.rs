//! Font family names: Typst keeps family names lowercased, Word wants the
//! real name ("Times New Roman", not "times new roman").

use crate::model::{Block, Document, Drawing, Inline, RunProps};

/// Replaces lowercased family names with the font book's real names, or
/// title case when the family is not installed.
pub fn restore_family_names(doc: &mut Document, known: &[String]) {
    let fix = |props: &mut RunProps| {
        if let Some(font) = &mut props.font {
            *font = proper_name(font, known);
        }
    };
    visit_blocks(&mut doc.body, &fix);
    let furniture = doc.section.furniture.iter_mut().chain(doc.section.first_page_furniture.iter_mut().flatten());
    for drawing in furniture {
        if let Drawing::TextBox { inlines, .. } = drawing {
            visit_inlines(inlines, &fix);
        }
    }
}

fn proper_name(name: &str, known: &[String]) -> String {
    if let Some(real) = known.iter().find(|k| k.eq_ignore_ascii_case(name)) {
        return real.clone();
    }
    name.split(' ')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn visit_blocks(blocks: &mut [Block], fix: &impl Fn(&mut RunProps)) {
    for block in blocks {
        match block {
            Block::Paragraph(par) => {
                fix(&mut par.props.mark);
                visit_inlines(&mut par.inlines, fix);
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| row.cells.iter_mut()) {
                    visit_blocks(&mut cell.blocks, fix);
                }
            }
        }
    }
}

fn visit_inlines(inlines: &mut [Inline], fix: &impl Fn(&mut RunProps)) {
    for inline in inlines {
        match inline {
            Inline::Text { props, .. } | Inline::Tab { props } | Inline::Field { props, .. } => fix(props),
            Inline::Break | Inline::Picture(_) | Inline::Drawing(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_known_and_title_cases_unknown() {
        let known = vec!["Times New Roman".to_string()];
        assert_eq!(proper_name("times new roman", &known), "Times New Roman");
        assert_eq!(proper_name("liberation serif", &known), "Liberation Serif");
    }
}
