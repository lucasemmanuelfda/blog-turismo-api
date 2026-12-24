use unicode_normalization::UnicodeNormalization;

/// Strips combining marks and non-ASCII characters after NFKD decomposition.
pub fn ascii_fold(text: &str) -> String {
    text.nfkd()
        .filter(|c| c.is_ascii())
        .collect::<String>()
}

/// Converts text into a URL-friendly slug (underscores become hyphens, multiple hyphens collapse).
pub fn slugify(text: &str, max_len: usize) -> String {
    let folded = ascii_fold(text).to_ascii_lowercase().replace('_', "-");
    let mut out = String::with_capacity(folded.len().min(max_len));
    let mut prev_dash = true; // trims leading '-'
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= max_len {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Returns a unique slug by appending `-2`, `-3`, ... when the base already exists.
pub fn unique_slug(text: &str, existing_slugs: &[String]) -> String {
    let base = slugify(text, 200);
    if !existing_slugs.iter().any(|s| s == &base) {
        return base;
    }
    let mut counter = 2usize;
    loop {
        let candidate = format!("{base}-{counter}");
        if !existing_slugs.iter().any(|s| s == &candidate) {
            return candidate;
        }
        counter += 1;
    }
}

/// Normalizes a tag or text key for accent-insensitive comparison.
pub fn norm_text(text: &str) -> String {
    let folded = ascii_fold(text).to_ascii_lowercase();
    let mut out = String::with_capacity(folded.len());
    let mut prev_space = true;
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Normalizes a tag replacing `-`/`_` with spaces and collapsing whitespace.
pub fn norm_tag(tag: &str) -> String {
    let folded = ascii_fold(tag).to_ascii_lowercase();
    let mut out = String::with_capacity(folded.len());
    let mut prev_space = true;
    for ch in folded.chars() {
        if ch == '-' || ch == '_' || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}
