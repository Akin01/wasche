//! Phone normalization, template variable interpolation, and anti-ban pacing simulation.

use rand::Rng;
/// Normalizes a raw phone number into standard E.164 and WhatsApp JID.
///
/// Equivalent to [`normalize_phone_number_with_default`] without a default country code.
pub fn normalize_phone_number(raw: &str) -> Option<(String, String)> {
    normalize_phone_number_with_default(raw, None)
}

/// Normalizes a raw phone number into `(+E164, digits@s.whatsapp.net)`.
///
/// - Formatting characters (spaces, dashes, parentheses, dots, slashes) are stripped; any
///   letter makes the number invalid. A trailing `@server` suffix (a JID) is ignored.
/// - A leading `+` or `00` marks an international number that is taken as-is.
/// - A leading trunk `0` (e.g. `0812...`) needs `default_country_code` (e.g. `"62"`): the
///   trunk zeros are dropped and the code is prepended. Without a default code it is invalid.
/// - Any other digit string is taken as already including its country code.
///
/// The result must be 8 to 15 digits with a country code from 1 to 999 (no leading zero).
pub fn normalize_phone_number_with_default(
    raw: &str,
    default_country_code: Option<&str>,
) -> Option<(String, String)> {
    let number = raw.split('@').next().unwrap_or_default().trim();
    if number.is_empty() || number.chars().any(char::is_alphabetic) {
        return None;
    }

    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let digits = if number.starts_with('+') {
        digits
    } else if let Some(international) = digits.strip_prefix("00") {
        international.to_string()
    } else if digits.starts_with('0') {
        let code = parse_country_code(default_country_code?)?;
        format!("{code}{}", digits.trim_start_matches('0'))
    } else {
        digits
    };

    if !(8..=15).contains(&digits.len()) || digits.starts_with('0') {
        return None;
    }

    let phone_e164 = format!("+{digits}");
    let jid = format!("{digits}@s.whatsapp.net");
    Some((phone_e164, jid))
}

/// Explains why [`normalize_phone_number_with_default`] rejected `raw`.
pub fn invalid_phone_reason(raw: &str, default_country_code: Option<&str>) -> String {
    let number = raw.split('@').next().unwrap_or_default().trim();
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let reason = if number.is_empty() {
        "Phone number is empty"
    } else if number.chars().any(char::is_alphabetic) {
        "Phone number contains letters"
    } else if !number.starts_with('+') && !digits.starts_with("00") && digits.starts_with('0') {
        if default_country_code.and_then(parse_country_code).is_none() {
            "Local number starting with 0 needs a default country code"
        } else {
            "Phone number must have 8-15 digits including the country code"
        }
    } else {
        "Phone number must have 8-15 digits including a country code (1-999)"
    };
    reason.to_string()
}

/// Parses a dialing code such as `"62"`, `"+62"` or `"1"` into its digits.
///
/// Returns `None` unless the code is 1 to 3 digits without a leading zero (+1 to +999).
pub fn parse_country_code(raw: &str) -> Option<String> {
    let code = raw.trim().trim_start_matches('+');
    let valid = (1..=3).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_digit())
        && !code.starts_with('0');
    valid.then(|| code.to_string())
}

/// Normalizes a custom-field / spreadsheet header name into a template key:
/// trim, lowercase, collapse every run of characters outside ASCII `[a-z0-9]` into a single
/// `_`, and strip leading/trailing `_` (e.g. `" Invoice  No. "` → `invoice_no`).
pub fn normalize_field_key(raw: &str) -> String {
    let mut key = String::with_capacity(raw.len());
    let mut pending_separator = false;
    for ch in raw.trim().chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if pending_separator && !key.is_empty() {
                key.push('_');
            }
            pending_separator = false;
            key.push(ch);
        } else {
            pending_separator = true;
        }
    }
    key
}

/// Variables every campaign template can use, whatever its recipients carry. They win over an
/// imported column with the same key.
pub const BUILTIN_TEMPLATE_VARIABLES: [&str; 7] = [
    "name",
    "first_name",
    "phone",
    "jid",
    "sender_name",
    "sender_first_name",
    "device_name",
];

/// The account sending a campaign message, for the sender variables.
#[derive(Clone, Copy, Debug, Default)]
pub struct TemplateSender<'a> {
    /// Its WhatsApp profile name: `{sender_name}` and `{sender_first_name}`.
    pub profile_name: Option<&'a str>,
    /// Its device name in Wasche (the account id): `{device_name}`.
    pub device_name: Option<&'a str>,
}

/// Interpolates template tokens such as `{name}`, `{first_name}`, `{phone}`, `{jid}`,
/// `{sender_name}`, `{sender_first_name}`, `{device_name}`, and any custom properties present
/// in `custom_fields_json`. `{{name}}` (older templates and clients) is accepted too, so stored
/// campaigns keep rendering. A sender value that is missing renders empty.
pub fn interpolate_template(
    template: &str,
    display_name: Option<&str>,
    phone_number: &str,
    jid: &str,
    custom_fields_json: Option<&str>,
    sender: TemplateSender<'_>,
) -> String {
    let mut result = template.to_string();

    let full_name = display_name.unwrap_or_default().trim();
    let first_name = full_name.split_whitespace().next().unwrap_or_default();
    let sender_name = sender.profile_name.unwrap_or_default().trim();
    let sender_first_name = sender_name.split_whitespace().next().unwrap_or_default();
    let device_name = sender.device_name.unwrap_or_default().trim();

    // Standard variable replacements
    result = replace_token_variations(&result, "name", full_name);
    result = replace_token_variations(&result, "first_name", first_name);
    result = replace_token_variations(&result, "phone", phone_number);
    result = replace_token_variations(&result, "phone_number", phone_number);
    result = replace_token_variations(&result, "jid", jid);
    result = replace_token_variations(&result, "sender_name", sender_name);
    result = replace_token_variations(&result, "sender_first_name", sender_first_name);
    result = replace_token_variations(&result, "device_name", device_name);

    // Custom fields from JSON if provided
    if let Some(json_str) = custom_fields_json {
        if let Ok(serde_json::Value::Object(map)) =
            serde_json::from_str::<serde_json::Value>(json_str)
        {
            for (key, val) in map {
                let string_val = match val {
                    serde_json::Value::String(s) => s,
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    other => other.to_string(),
                };
                result = replace_token_variations(&result, &key, &string_val);
            }
        }
    }

    result
}

fn replace_token_variations(text: &str, key: &str, value: &str) -> String {
    let lower_key = key.trim().to_lowercase();
    // Spreadsheet imports snake_case their headers ("Invoice No" → `invoice_no`), so tokens
    // and keys also match when both normalize to the same field key.
    let normalized_key = normalize_field_key(key);
    let matches_key = |token: &str| {
        token.trim().to_lowercase() == lower_key
            || (!normalized_key.is_empty() && normalize_field_key(token) == normalized_key)
    };
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    // Token matching supporting both {{token}} and {token}
    while let Some(c) = chars.next() {
        if c == '{' {
            let is_double = chars.peek() == Some(&'{');
            if is_double {
                chars.next(); // consume second '{'
            }

            let mut token_name = String::new();
            let mut closed = false;

            while let Some(&tc) = chars.peek() {
                if tc == '}' {
                    chars.next();
                    if is_double && chars.peek() == Some(&'}') {
                        chars.next();
                    }
                    closed = true;
                    break;
                } else if tc == '\n' || tc == '{' {
                    break;
                } else {
                    token_name.push(tc);
                    chars.next();
                }
            }

            if closed && matches_key(&token_name) {
                output.push_str(value);
            } else {
                output.push('{');
                if is_double {
                    output.push('{');
                }
                output.push_str(&token_name);
                if closed {
                    output.push('}');
                    if is_double {
                        output.push('}');
                    }
                }
            }
        } else {
            output.push(c);
        }
    }

    output
}

/// Calculates dynamic typing simulation duration in milliseconds:
/// clamp(len * (30..=50) ms, 1500, 8000)
pub fn calculate_typing_duration_ms(text_len: usize) -> u64 {
    let mut rng = rand::rng();
    let ms_per_char: u64 = rng.random_range(30..=50);
    (text_len as u64 * ms_per_char).clamp(1500, 8000)
}

/// Calculates jitter cooldown delay in seconds between recipients:
/// random in [min_secs, max_secs] (min clamped to >= 10s)
pub fn calculate_jitter_delay_secs(min_secs: u32, max_secs: u32) -> u64 {
    let min_s = min_secs.max(10) as u64;
    let max_s = max_secs.max(min_s as u32) as u64;
    let mut rng = rand::rng();
    rng.random_range(min_s..=max_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_phone_normalization() {
        let (phone, jid) = normalize_phone_number("+62 (859) 2255-4688").unwrap();
        assert_eq!(phone, "+6285922554688");
        assert_eq!(jid, "6285922554688@s.whatsapp.net");

        let (phone2, jid2) = normalize_phone_number("0014155552671").unwrap();
        assert_eq!(phone2, "+14155552671");
        assert_eq!(jid2, "14155552671@s.whatsapp.net");

        assert!(normalize_phone_number("12345").is_none());
    }

    #[test]
    fn test_phone_normalization_international_formats() {
        let ok = |raw: &str, cc: Option<&str>| {
            normalize_phone_number_with_default(raw, cc).map(|(phone, _)| phone)
        };

        assert_eq!(
            ok("+1 (415) 555-2671", None).as_deref(),
            Some("+14155552671")
        );
        assert_eq!(ok("447911123456", None).as_deref(), Some("+447911123456"));
        assert_eq!(ok("628123456789", None).as_deref(), Some("+628123456789"));
        assert_eq!(
            ok("00 44 7911 123456", None).as_deref(),
            Some("+447911123456")
        );
        assert_eq!(
            ok("+998 90 123 45 67", None).as_deref(),
            Some("+998901234567")
        );

        // Trunk-prefixed local numbers need a default country code.
        assert_eq!(
            ok("0812-3456-789", Some("62")).as_deref(),
            Some("+628123456789")
        );
        assert_eq!(
            ok("0812.3456.789", Some("+62")).as_deref(),
            Some("+628123456789")
        );
        assert_eq!(ok("0812-3456-789", None), None);
        assert_eq!(ok("0812-3456-789", Some("")), None);
        assert_eq!(ok("0812-3456-789", Some("0062")), None);
        // A default code never rewrites numbers that already carry one.
        assert_eq!(
            ok("+1 415 555 2671", Some("62")).as_deref(),
            Some("+14155552671")
        );
        assert_eq!(
            ok("447911123456", Some("62")).as_deref(),
            Some("+447911123456")
        );

        // JIDs normalize to their number.
        let (phone, jid) =
            normalize_phone_number_with_default("628123456789@s.whatsapp.net", None).unwrap();
        assert_eq!(phone, "+628123456789");
        assert_eq!(jid, "628123456789@s.whatsapp.net");

        // Too short, too long, letters, empty, bad country code.
        assert_eq!(ok("+1234567", None), None);
        assert_eq!(ok("+1234567890123456", None), None);
        assert_eq!(ok("6.28123456789E+11", None), None);
        assert_eq!(ok("call me", None), None);
        assert_eq!(ok("   ", None), None);
        assert_eq!(ok("+0812345678", None), None);
    }

    #[test]
    fn test_country_code_and_field_key() {
        assert_eq!(parse_country_code("62").as_deref(), Some("62"));
        assert_eq!(parse_country_code(" +1 ").as_deref(), Some("1"));
        assert_eq!(parse_country_code("999").as_deref(), Some("999"));
        assert_eq!(parse_country_code("1000"), None);
        assert_eq!(parse_country_code("062"), None);
        assert_eq!(parse_country_code("abc"), None);

        assert_eq!(normalize_field_key(" Invoice  No. "), "invoice_no");
        assert_eq!(normalize_field_key("Due-Date/2"), "due_date_2");
        assert_eq!(normalize_field_key("discount"), "discount");
        assert_eq!(normalize_field_key("Café Name"), "caf_name");
        assert_eq!(normalize_field_key("__"), "");
    }

    #[test]
    fn test_template_interpolation() {
        let template = "Hello {{name}} (or should I call you {first_name}?), your number is {{phone}} and discount code is {{discount}}!";
        let custom = r#"{"discount": "VIP2026"}"#;
        let res = interpolate_template(
            template,
            Some("Johnathan Doe"),
            "+1234567890",
            "1234567890@s.whatsapp.net",
            Some(custom),
            TemplateSender::default(),
        );
        assert_eq!(
            res,
            "Hello Johnathan Doe (or should I call you Johnathan?), your number is +1234567890 and discount code is VIP2026!"
        );
    }

    #[test]
    fn test_template_interpolation_imported_snake_case_keys() {
        let custom = r#"{"invoice_no": "INV-42", "due_date": "2026-12-01", "Promo Code": "X1"}"#;
        let res = interpolate_template(
            "{{invoice_no}} / {{Invoice No}} / {due_date} / {{promo_code}} / {{missing}}",
            None,
            "+628123456789",
            "628123456789@s.whatsapp.net",
            Some(custom),
            TemplateSender::default(),
        );
        assert_eq!(res, "INV-42 / INV-42 / 2026-12-01 / X1 / {{missing}}");
    }

    #[test]
    fn test_template_interpolation_sender_name() {
        let template =
            "Hi {first_name}, {sender_first_name} here ({{Sender Name}}, {device_name}).";
        let render =
            |profile_name: Option<&str>, device_name: Option<&str>, custom: Option<&str>| {
                interpolate_template(
                    template,
                    Some("Ana Putri"),
                    "+628123456789",
                    "628123456789@s.whatsapp.net",
                    custom,
                    TemplateSender {
                        profile_name,
                        device_name,
                    },
                )
            };

        assert_eq!(
            render(Some(" Budi Santoso "), Some("Sales Team"), None),
            "Hi Ana, Budi here (Budi Santoso, Sales Team)."
        );
        // An imported column with the same key does not override the sending account's values.
        assert_eq!(
            render(
                Some("Budi"),
                Some("sales"),
                Some(r#"{"sender_name": "Imported", "device_name": "Imported"}"#)
            ),
            "Hi Ana, Budi here (Budi, sales)."
        );
        // No profile name: those tokens render empty, the device name and the rest still fill in.
        assert_eq!(
            render(None, Some("sales"), None),
            "Hi Ana,  here (, sales)."
        );
        assert_eq!(render(Some("  "), None, None), "Hi Ana,  here (, ).");
    }

    #[test]
    fn test_timing_ranges() {
        let typing_short = calculate_typing_duration_ms(5);
        assert!((1500..=8000).contains(&typing_short));

        let typing_long = calculate_typing_duration_ms(500);
        assert_eq!(typing_long, 8000);

        let jitter = calculate_jitter_delay_secs(25, 90);
        assert!((25..=90).contains(&jitter));
    }
}
