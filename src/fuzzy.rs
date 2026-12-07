//! Small fuzzy matcher for the filter field. Every word of the query has to
//! appear in the text, as a substring when it can, or else as a subsequence
//! (letters in order, with gaps). Case and accents are ignored.

/// Character positions in `text` that matched, or `None` if some word didn't.
pub fn matches(query: &str, text: &str) -> Option<Vec<usize>> {
    let hay: Vec<char> = text.chars().map(fold).collect();
    let mut hits = Vec::new();
    for word in query.split_whitespace() {
        let word: Vec<char> = word.chars().map(fold).collect();
        hits.extend(substring(&word, &hay).or_else(|| subsequence(&word, &hay))?);
    }
    hits.sort_unstable();
    hits.dedup();
    Some(hits)
}

fn substring(word: &[char], hay: &[char]) -> Option<Vec<usize>> {
    let start = hay.windows(word.len()).position(|w| w == word)?;
    Some((start..start + word.len()).collect())
}

fn subsequence(word: &[char], hay: &[char]) -> Option<Vec<usize>> {
    let mut hits = Vec::with_capacity(word.len());
    let mut from = 0;
    for c in word {
        let at = from + hay[from..].iter().position(|h| h == c)?;
        hits.push(at);
        from = at + 1;
    }
    Some(hits)
}

/// Lowercase, without the accents used in Portuguese.
fn fold(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_wins_over_subsequence() {
        assert_eq!(matches("pr", "Importação PR"), Some(vec![11, 12]));
    }

    #[test]
    fn ignores_case_and_accents() {
        assert!(matches("sessao", "Sessão").is_some());
    }

    #[test]
    fn every_word_must_match() {
        assert!(matches("pr 42", "Review PR #42 of the docs").is_some());
        assert!(matches("pr 99", "Review PR #42 of the docs").is_none());
    }

    #[test]
    fn subsequence_with_gaps() {
        assert_eq!(matches("ram", "Review the auth module"), Some(vec![0, 11, 16]));
    }

    #[test]
    fn empty_query_matches_everything() {
        assert_eq!(matches("", "anything"), Some(vec![]));
    }
}
