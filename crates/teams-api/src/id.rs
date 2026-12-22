use crate::error::Error;

/// Accepts only IDs that stay a single URL path segment and a single `OData` string literal,
/// both as written and after the server percent-decodes them.
pub(crate) fn validate_id(kind: &'static str, id: &str) -> Result<(), Error> {
    if is_valid(id) {
        Ok(())
    } else {
        Err(Error::InvalidId {
            kind,
            id: id.to_owned(),
        })
    }
}

fn is_valid(id: &str) -> bool {
    if matches!(id, "" | "." | "..") {
        return false;
    }
    let mut bytes = id.bytes();
    while let Some(byte) = bytes.next() {
        let allowed = if byte == b'%' {
            decode_hex_pair(bytes.next(), bytes.next())
                .is_some_and(|decoded| decoded != b'.' && is_allowed(decoded))
        } else {
            is_allowed(byte)
        };
        if !allowed {
            return false;
        }
    }
    true
}

fn is_allowed(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~:@+=!".contains(&byte)
}

fn decode_hex_pair(high: Option<u8>, low: Option<u8>) -> Option<u8> {
    let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
    u8::try_from(digit(high)? * 16 + digit(low)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ids_of_each_kind() {
        for (kind, id) in [
            ("team", "4d1f9b2e-6c3a-4e8f-9a7b-1c2d3e4f5a6b"),
            ("channel", "19:abc_DEF-123@thread.tacv2"),
            ("channel", "19:0123456789abcdef@thread.skype"),
            ("channel", "19%3aabc123%40thread.tacv2"),
            ("chat", "19:4d1f9b2e-6c3a_1c2d3e4f-5a6b@unq.gbl.spaces"),
            ("chat", "19:meeting_MjdhNjM4YzUt@thread.v2"),
            ("chat", "19%3Aabc123@thread.v2"),
            ("chat", "48:notes"),
            ("user", "8b081ef6-4792-4def-b2c9-c363a1bf41d5"),
            ("user", "bob.smith+test@example.com"),
        ] {
            assert!(validate_id(kind, id).is_ok(), "{kind} {id:?}");
        }
    }

    #[test]
    fn rejects_ids_that_change_the_request() {
        for id in [
            "",
            ".",
            "..",
            "a/b",
            "x/../../me?a=b#",
            "a\\b",
            "a?b",
            "a#b",
            "a&b",
            "a'b",
            "a\"b",
            "a b",
            "a\nb",
            "å",
        ] {
            assert!(validate_id("chat", id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn rejects_encoded_characters_that_change_the_request() {
        for id in [
            "a%2fb", "a%2Fb", "a%5cb", "a%5Cb", "%2e", "%2e%2E", ".%2e", "a%2eb", "a%3fb", "a%23b",
            "a%27b", "a%22b", "a%00b", "a%252fb",
        ] {
            assert!(validate_id("chat", id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn rejects_malformed_percent_encoding() {
        for id in ["a%", "a%3", "a%zz", "a%+3"] {
            assert!(validate_id("chat", id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn error_names_the_invalid_id() {
        let error = validate_id("chat", "x/../../me").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with(r#"invalid chat ID "x/../../me""#),
            "{error}"
        );
    }
}
