//! Masks secrets in log lines; users attach these logs to bug reports.

use std::{borrow::Cow, sync::LazyLock};

use regex::{Captures, Regex};

/// Each pattern's `v` group is the secret.
static RULES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // GameStream pairing, as XML and as query parameters.
        r"(?i)<(?:pairingsecret|challengeresponse|encodedcipher|serverchallengeresp|clientpairingsecret)>(?P<v>[^<]+)<",
        r#"(?i)[?&](?:salt|rikey|clientchallenge|serverchallengeresp|clientpairingsecret|pairingsecret|pin)=(?P<v>[^&\s"']+)"#,
        r"login\.tailscale\.com/a/(?P<v>[A-Za-z0-9]+)",
        r"(?P<v>tskey-[A-Za-z0-9-]+)",
        r"(?P<v>eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+)",
        r#"(?i)["']?\b(?:access_token|refresh_token|id_token|account_token|token|auth_token|authkey|auth_key|api_key|apikey|master_key|sync_key_b64|passphrase|secret|client_secret|password|passwd|private_key|privkey|otp)\b["']?\s*[:=]\s*["']?(?P<v>[^"'\s,&}\]]{4,})"#,
        r"(?i)\b(?:Bearer|Basic)\s+(?P<v>[A-Za-z0-9._~+/=-]{8,})",
    ]
    .map(|p| Regex::new(p).expect("valid pattern"))
    .into()
});

static PEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN ([A-Z ]*)PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)").expect("valid pattern")
});

/// Keeps the first and last four characters, enough to tell two values apart.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= 12 {
        return "****".into();
    }
    let edge = |part: &[char]| part.iter().collect::<String>();
    format!("{}…{}", edge(&chars[..4]), edge(&chars[chars.len() - 4..]))
}

pub fn redact(text: &str) -> Cow<'_, str> {
    let mut out = PEM.replace_all(text, "-----BEGIN ${1}PRIVATE KEY----- [redacted]");
    for rule in RULES.iter() {
        if !rule.is_match(&out) {
            continue;
        }
        let next = rule.replace_all(&out, |c: &Captures| {
            let (whole, value) = (c.get(0).expect("group 0"), c.name("v").expect("group v"));
            if value.as_str() == "****" || value.as_str().contains('…') {
                return whole.as_str().to_owned();
            }
            let at = value.start() - whole.start();
            format!("{}{}{}", &whole.as_str()[..at], mask(value.as_str()), &whole.as_str()[at + value.len()..])
        });
        out = Cow::Owned(next.into_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_each_kind_of_secret() {
        for (text, secret) in [
            ("usbridge://connect?host=a&master_key=abcdef0123456789", "abcdef0123456789"),
            (r#"{"account_token":"abcdefghijklmnop"}"#, "abcdefghijklmnop"),
            ("Authorization: Bearer abcdefghijklmnop", "abcdefghijklmnop"),
            ("use tskey-auth-abcdefghijk please", "tskey-auth-abcdefghijk"),
            ("https://login.tailscale.com/a/0123456789abcdef", "0123456789abcdef"),
            ("<pairingsecret>0123456789abcdef0123</pairingsecret>", "0123456789abcdef0123"),
            ("-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----", "MIIabc"),
        ] {
            assert!(!redact(text).contains(secret), "{text}");
        }
    }

    #[test]
    fn leaves_ordinary_text_and_masked_text_alone() {
        assert_eq!(redact("RTT 14.2 ms on 192.168.1.5"), "RTT 14.2 ms on 192.168.1.5");
        let once = redact("master_key=abcdef0123456789").into_owned();
        assert_eq!(redact(&once), once);
    }

    #[test]
    fn mask_is_char_safe() {
        assert_eq!(mask("пароль"), "****");
        assert_eq!(mask("абвгдежзийклмн"), "абвг…клмн");
    }
}
