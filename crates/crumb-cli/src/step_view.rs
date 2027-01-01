//! Pieces of a step's line shared by the live view and a resumed session,
//! so both show a step the same way.

/// Longest description shown after a step's label, in characters.
const DESCRIPTION_CHARS: usize = 96;

/// `label`, followed by what the call was for when the model said so. The
/// description is one line, free of control characters, and clipped.
pub(crate) fn with_description(label: String, description: Option<&str>) -> String {
    let Some(description) = description.map(one_line).filter(|text| !text.is_empty()) else {
        return label;
    };
    format!("{label} — {description}")
}

fn one_line(text: &str) -> String {
    let words = text
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if words.chars().count() <= DESCRIPTION_CHARS {
        return words;
    }
    let mut clipped = words
        .chars()
        .take(DESCRIPTION_CHARS.saturating_sub(1))
        .collect::<String>();
    clipped.push('…');
    clipped
}

#[cfg(test)]
mod tests {
    use super::{DESCRIPTION_CHARS, with_description};

    #[test]
    fn description_follows_the_label_on_one_line() {
        assert_eq!(
            with_description(
                "Ran command · $ ls".to_owned(),
                Some("list\nthe\x1b files ")
            ),
            "Ran command · $ ls — list the files"
        );
        assert_eq!(with_description("Read file".to_owned(), None), "Read file");
        assert_eq!(
            with_description("Read file".to_owned(), Some("  ")),
            "Read file"
        );
    }

    #[test]
    fn long_descriptions_are_clipped() {
        let shown = with_description("Step".to_owned(), Some(&"word ".repeat(60)));
        let description = shown.split(" — ").nth(1).expect("description");
        assert_eq!(description.chars().count(), DESCRIPTION_CHARS);
        assert!(description.ends_with('…'));
    }
}
