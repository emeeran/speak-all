//! Language identification per paragraph (PRD N-7).

/// Detect an ISO 639-1 language code. Short or uncertain text falls back to `default`.
pub fn detect(text: &str, default: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 12 {
        return default.to_string();
    }
    match whatlang::detect(text) {
        Some(info) if info.is_reliable() || letters > 40 => iso1(info.lang()).unwrap_or(default).to_string(),
        _ => default.to_string(),
    }
}

fn iso1(l: whatlang::Lang) -> Option<&'static str> {
    use whatlang::Lang::*;
    Some(match l {
        Eng => "en", Spa => "es", Fra => "fr", Deu => "de", Ita => "it", Por => "pt", Rus => "ru", Ukr => "uk",
        Cmn => "zh", Jpn => "ja", Kor => "ko", Hin => "hi", Ben => "bn", Tam => "ta", Tel => "te", Mar => "mr",
        Guj => "gu", Kan => "kn", Mal => "ml", Pan => "pa", Urd => "ur", Ara => "ar", Pes => "fa", Heb => "he",
        Tur => "tr", Nld => "nl", Pol => "pl", Ces => "cs", Slk => "sk", Swe => "sv", Dan => "da", Nob => "nb",
        Fin => "fi", Ell => "el", Hun => "hu", Ron => "ro", Bul => "bg", Hrv => "hr", Srp => "sr", Slv => "sl",
        Vie => "vi", Tha => "th", Ind => "id", Tgl => "tl", Afr => "af", Cat => "ca", Lit => "lt",
        Lav => "lv", Est => "et", Bel => "be", Aze => "az", Kat => "ka", Hye => "hy", Nep => "ne", Sin => "si",
        Mya => "my", Khm => "km", Amh => "am", Zul => "zu", Epo => "eo", Lat => "la",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn detects_languages() {
        assert_eq!(super::detect("The quick brown fox jumps over the lazy dog every single morning.", "en"), "en");
        assert_eq!(super::detect("El rápido zorro marrón salta sobre el perro perezoso todas las mañanas.", "en"), "es");
        assert_eq!(super::detect("ok", "en"), "en");
    }
}
