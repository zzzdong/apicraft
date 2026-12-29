//! Authentication helpers: AWS SigV4 signing, OAuth 2.0 token acquisition, JWT decoding and
//! shared hashing primitives.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ring::digest;
use ring::hmac;

use crate::state::{AppSettings, AuthSpec, CompiledRequest, OAuthGrant};

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn sha256_bytes(data: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, data).as_ref().to_vec()
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex(&sha256_bytes(data))
}

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&key, data).as_ref().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(crate) fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (chunk.get(1).map(|&b| u32::from(b)).unwrap_or(0) << 8)
            | chunk.get(2).map(|&b| u32::from(b)).unwrap_or(0);
        out.push(BASE64URL[((n >> 18) & 63) as usize] as char);
        out.push(BASE64URL[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64URL[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(BASE64URL[(n & 63) as usize] as char);
        }
    }
    out
}

pub(crate) fn base64_url_decode(input: &str) -> Option<Vec<u8>> {
    let mut values = Vec::with_capacity(input.len());
    for byte in input.bytes() {
        if byte == b'=' {
            continue;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        values.push(value);
    }
    let mut out = Vec::with_capacity(values.len() * 3 / 4);
    let mut i = 0;
    while i + 1 < values.len() {
        let a = values[i];
        let b = values[i + 1];
        out.push((a << 2) | (b >> 4));
        if i + 2 < values.len() {
            let c = values[i + 2];
            out.push((b << 4) | (c >> 2));
            if i + 3 < values.len() {
                let d = values[i + 3];
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Some(out)
}

fn random_bytes(len: usize) -> Vec<u8> {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let mut out = Vec::with_capacity(len);
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ (SEQ
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ ((std::process::id() as u64) << 32);
    while out.len() < len {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.extend_from_slice(&seed.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// Generates a PKCE verifier and its S256 challenge.
pub(crate) fn generate_pkce() -> (String, String) {
    let verifier = base64_url_encode(&random_bytes(32));
    let challenge = base64_url_encode(&sha256_bytes(verifier.as_bytes()));
    (verifier, challenge)
}

pub(crate) fn random_state() -> String {
    base64_url_encode(&random_bytes(16))
}

/// Percent encoding per RFC 3986 unreserved set, used for OAuth form parameters and SigV4.
fn aws_encode(input: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else if keep_slash && byte == b'/' {
            out.push('/');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Calendar date/time in UTC for SigV4 (`YYYYMMDD`, `YYYYMMDDTHHMMSSZ`).
fn utc_stamp(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let date = format!("{year:04}{month:02}{day:02}");
    let datetime = format!(
        "{date}T{:02}{:02}{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    (date, datetime)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// Signs an outgoing request with AWS Signature Version 4, mutating its headers in place.
pub(crate) fn sign_aws_sigv4(
    headers: &mut Vec<(String, String)>,
    method: &http::Method,
    url: &str,
    body: &[u8],
    auth: &AuthSpec,
) -> Result<(), String> {
    let access_key = auth.aws_access_key.trim();
    let secret_key = auth.aws_secret_key.trim();
    if access_key.is_empty() || secret_key.is_empty() {
        return Err("AWS SigV4 requires an access key and secret key.".to_owned());
    }
    let region = if auth.aws_region.trim().is_empty() {
        "us-east-1"
    } else {
        auth.aws_region.trim()
    };
    let service = if auth.aws_service.trim().is_empty() {
        "execute-api"
    } else {
        auth.aws_service.trim()
    };
    let uri: http::Uri = url
        .parse()
        .map_err(|err| format!("AWS SigV4 requires a valid URL: {err}"))?;
    let host = uri
        .authority()
        .map(|authority| {
            let text = authority.as_str();
            text.rsplit_once('@').map(|(_, host)| host).unwrap_or(text)
        })
        .ok_or_else(|| "AWS SigV4 requires a URL with a host".to_owned())?
        .to_owned();

    let (date_stamp, amz_date) = utc_stamp(now_secs());
    let payload_hash = sha256_hex(body);
    crate::state::http::set_header(headers, "Host".to_owned(), host.clone());
    crate::state::http::set_header(headers, "X-Amz-Date".to_owned(), amz_date.clone());
    crate::state::http::set_header(
        headers,
        "X-Amz-Content-Sha256".to_owned(),
        payload_hash.clone(),
    );
    if !auth.aws_session_token.trim().is_empty() {
        crate::state::http::set_header(
            headers,
            "X-Amz-Security-Token".to_owned(),
            auth.aws_session_token.trim().to_owned(),
        );
    }

    let canonical_uri = aws_encode(&percent_decode(uri.path()), true);
    let canonical_uri = if canonical_uri.is_empty() {
        "/".to_owned()
    } else {
        canonical_uri
    };
    let mut query_pairs: Vec<(String, String)> = uri
        .query()
        .map(|query| {
            query
                .split('&')
                .filter(|part| !part.is_empty())
                .map(|part| {
                    let (name, value) = part.split_once('=').unwrap_or((part, ""));
                    (
                        aws_encode(&percent_decode(name), false),
                        aws_encode(&percent_decode(value), false),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    query_pairs.sort();
    let canonical_query = query_pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&");

    let mut canonical_headers: Vec<(String, String)> = Vec::new();
    for (name, value) in headers.iter() {
        let key = name.trim().to_ascii_lowercase();
        if key == "authorization" {
            continue;
        }
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((_, existing)) = canonical_headers
            .iter_mut()
            .find(|(existing, _)| *existing == key)
        {
            existing.push(',');
            existing.push_str(&value);
        } else {
            canonical_headers.push((key, value));
        }
    }
    canonical_headers.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical_headers_text = canonical_headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect::<String>();
    let signed_headers = canonical_headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.as_str(),
        canonical_uri,
        canonical_query,
        canonical_headers_text,
        signed_headers,
        payload_hash
    );
    let scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let k_date = hmac_sha256(
        format!("AWS4{secret_key}").as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );
    crate::state::http::set_header(headers, "Authorization".to_owned(), authorization);
    Ok(())
}

/// Decoded JWT header/claims.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DecodedJwt {
    pub header: serde_json::Value,
    pub claims: serde_json::Value,
}

pub fn decode_jwt(token: &str) -> Result<DecodedJwt, String> {
    let token = token.trim().trim_start_matches("Bearer ").trim();
    let mut parts = token.split('.');
    let header_part = parts.next().ok_or("JWT has no header")?;
    let claims_part = parts.next().ok_or("JWT has no payload")?;
    let _signature = parts.next();
    let header_bytes = base64_url_decode(header_part).ok_or("Invalid JWT header encoding")?;
    let claims_bytes = base64_url_decode(claims_part).ok_or("Invalid JWT payload encoding")?;
    let header: serde_json::Value = serde_json::from_slice(&header_bytes)
        .map_err(|err| format!("Invalid JWT header JSON: {err}"))?;
    let claims: serde_json::Value = serde_json::from_slice(&claims_bytes)
        .map_err(|err| format!("Invalid JWT payload JSON: {err}"))?;
    Ok(DecodedJwt { header, claims })
}

/// Short human-readable summary of a JWT for the Auth panel.
pub fn jwt_summary(token: &str) -> Option<String> {
    let decoded = decode_jwt(token).ok()?;
    let alg = decoded
        .header
        .get("alg")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?");
    let exp = decoded
        .claims
        .get("exp")
        .and_then(serde_json::Value::as_u64);
    let sub = decoded
        .claims
        .get("sub")
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned());
    let mut summary = format!("JWT alg={alg} sub={sub}");
    if let Some(exp) = exp {
        let now = now_secs();
        if exp <= now {
            summary.push_str(&format!(" exp={exp} (expired)"));
        } else {
            summary.push_str(&format!(" exp={exp} (in {}s)", exp - now));
        }
    }
    Some(summary)
}

/// OAuth 2.0 token endpoint response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OAuthToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
    pub token_type: Option<String>,
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{}={}", aws_encode(name, false), aws_encode(value, false)))
        .collect::<Vec<_>>()
        .join("&")
}

fn oauth_request(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    form: &str,
    settings: &AppSettings,
) -> Result<OAuthToken, String> {
    if token_url.trim().is_empty() {
        return Err("OAuth2 token URL is required.".to_owned());
    }
    let mut headers = vec![
        (
            "Content-Type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        ),
        ("Accept".to_owned(), "application/json".to_owned()),
    ];
    if !client_secret.is_empty() {
        let credentials =
            crate::util::base64_encode(format!("{client_id}:{client_secret}").as_bytes());
        headers.push(("Authorization".to_owned(), format!("Basic {credentials}")));
    }
    let request = CompiledRequest {
        method: http::Method::POST,
        url: token_url.trim().to_owned(),
        headers,
        body: form.as_bytes().to_vec(),
        strip_on_redirect: Vec::new(),
    };
    let outcome = crate::state::http::execute_http(
        request,
        settings.clone(),
        tokio_util::sync::CancellationToken::new(),
        None,
    )
    .map_err(|err| format!("OAuth2 token request failed: {err}"))?;
    let response = outcome.response;
    let text = if let Some(path) = &response.body_file {
        std::fs::read_to_string(path).unwrap_or_else(|_| response.body.clone())
    } else {
        response.body.clone()
    };
    if let Some(path) = response.body_file {
        std::fs::remove_file(path).ok();
    }
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "OAuth2 token endpoint returned {}: {}",
            response.status,
            text.chars().take(200).collect::<String>()
        ));
    }
    parse_oauth_token(&text)
}

fn parse_oauth_token(text: &str) -> Result<OAuthToken, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|err| format!("Invalid OAuth2 token response: {err}"))?;
    let access_token = value
        .get("access_token")
        .and_then(serde_json::Value::as_str)
        .ok_or("OAuth2 token response has no access_token")?
        .to_owned();
    let refresh_token = value
        .get("refresh_token")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let expires_in = value.get("expires_in").and_then(|item| {
        item.as_u64()
            .or_else(|| item.as_str().and_then(|text| text.parse().ok()))
    });
    let token_type = value
        .get("token_type")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Ok(OAuthToken {
        access_token,
        refresh_token,
        expires_in,
        token_type,
    })
}

pub(crate) fn oauth_client_credentials_token(
    auth: &AuthSpec,
    settings: &AppSettings,
) -> Result<OAuthToken, String> {
    let body = form_encode(&[
        ("grant_type", "client_credentials"),
        ("scope", &auth.oauth_scope),
        ("client_id", &auth.oauth_client_id),
    ]);
    oauth_request(
        &auth.oauth_token_url,
        &auth.oauth_client_id,
        &auth.oauth_client_secret,
        &body,
        settings,
    )
}

pub(crate) fn oauth_exchange_code(
    auth: &AuthSpec,
    code: &str,
    settings: &AppSettings,
) -> Result<OAuthToken, String> {
    let body = form_encode(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &auth.oauth_redirect_uri),
        ("client_id", &auth.oauth_client_id),
        ("code_verifier", &auth.oauth_code_verifier),
    ]);
    oauth_request(
        &auth.oauth_token_url,
        &auth.oauth_client_id,
        &auth.oauth_client_secret,
        &body,
        settings,
    )
}

pub(crate) fn oauth_refresh_token(
    auth: &AuthSpec,
    settings: &AppSettings,
) -> Result<OAuthToken, String> {
    let body = form_encode(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &auth.oauth_refresh_token),
        ("client_id", &auth.oauth_client_id),
    ]);
    oauth_request(
        &auth.oauth_token_url,
        &auth.oauth_client_id,
        &auth.oauth_client_secret,
        &body,
        settings,
    )
}

/// Builds the authorization URL for the PKCE authorization-code flow.
pub(crate) fn oauth_authorization_url(
    auth: &AuthSpec,
    state: &str,
    code_challenge: &str,
) -> String {
    let base = auth.oauth_auth_url.trim();
    let separator = if base.contains('?') { '&' } else { '?' };
    let query = form_encode(&[
        ("response_type", "code"),
        ("client_id", &auth.oauth_client_id),
        ("redirect_uri", &auth.oauth_redirect_uri),
        ("scope", &auth.oauth_scope),
        ("state", state),
        ("code_challenge", code_challenge),
        ("code_challenge_method", "S256"),
    ]);
    format!("{base}{separator}{query}")
}

fn store_token(auth: &mut AuthSpec, token: OAuthToken) {
    auth.oauth_access_token = token.access_token;
    if let Some(refresh) = token.refresh_token {
        auth.oauth_refresh_token = refresh;
    }
    auth.oauth_expires_at = token
        .expires_in
        .map(|seconds| now_secs().saturating_add(seconds))
        .unwrap_or(0);
}

/// Ensures the OAuth2 auth config has a valid access token, refreshing/fetching if possible.
pub(crate) fn ensure_oauth_token(
    auth: &mut AuthSpec,
    settings: &AppSettings,
) -> Result<(), String> {
    if auth.auth_type != crate::state::AuthType::OAuth2 {
        return Ok(());
    }
    let token_valid = !auth.oauth_access_token.is_empty()
        && (auth.oauth_expires_at == 0 || auth.oauth_expires_at > now_secs().saturating_add(30));
    if token_valid {
        return Ok(());
    }
    if !auth.oauth_refresh_token.is_empty() {
        let token = oauth_refresh_token(auth, settings)?;
        store_token(auth, token);
        return Ok(());
    }
    if auth.oauth_grant == OAuthGrant::ClientCredentials {
        let token = oauth_client_credentials_token(auth, settings)?;
        store_token(auth, token);
        return Ok(());
    }
    if !auth.oauth_access_token.is_empty() && auth.oauth_expires_at <= now_secs() {
        return Err("OAuth2 access token expired; obtain a new token.".to_owned());
    }
    Err("OAuth2 authorization required; complete the authorization code flow first.".to_owned())
}

/// Applies a manually entered authorization code exchange (PKCE) or client credentials fetch.
pub(crate) fn oauth_fetch_authorization_code(
    auth: &mut AuthSpec,
    code: &str,
    settings: &AppSettings,
) -> Result<(), String> {
    let token = oauth_exchange_code(auth, code.trim(), settings)?;
    store_token(auth, token);
    Ok(())
}

pub(crate) fn oauth_fetch_client_credentials(
    auth: &mut AuthSpec,
    settings: &AppSettings,
) -> Result<(), String> {
    let token = oauth_client_credentials_token(auth, settings)?;
    store_token(auth, token);
    Ok(())
}

pub(crate) fn oauth_fetch_refresh(
    auth: &mut AuthSpec,
    settings: &AppSettings,
) -> Result<(), String> {
    let token = oauth_refresh_token(auth, settings)?;
    store_token(auth, token);
    Ok(())
}

/// Generates a fresh PKCE verifier/challenge and stores the verifier in `auth`.
pub(crate) fn oauth_prepare_pkce(auth: &mut AuthSpec) -> (String, String) {
    let (verifier, challenge) = generate_pkce();
    auth.oauth_code_verifier = verifier;
    (auth.oauth_code_verifier.clone(), challenge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_roundtrip_and_jwt_decode() {
        let header = base64_url_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = base64_url_encode(br#"{"sub":"alice","exp":4102444800}"#);
        let token = format!("{header}.{payload}.sig");
        let decoded = decode_jwt(&token).expect("decode");
        assert_eq!(decoded.header["alg"], "HS256");
        assert_eq!(decoded.claims["sub"], "alice");
        assert!(jwt_summary(&token).unwrap().contains("alg=HS256"));
    }

    #[test]
    fn aws_sigv4_signs_deterministic_canonical_request() {
        let auth = AuthSpec {
            auth_type: crate::state::AuthType::AwsSigV4,
            aws_access_key: "AKIDEXAMPLE".to_owned(),
            aws_secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".to_owned(),
            aws_region: "us-east-1".to_owned(),
            aws_service: "iam".to_owned(),
            ..AuthSpec::default()
        };
        let mut headers = vec![("Host".to_owned(), "iam.amazonaws.com".to_owned())];
        sign_aws_sigv4(
            &mut headers,
            &http::Method::GET,
            "https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08",
            b"",
            &auth,
        )
        .expect("sign");
        let authorization = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .map(|(_, value)| value.clone())
            .unwrap();
        assert!(authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"));
        assert!(authorization.contains("SignedHeaders="));
        assert!(authorization.contains("Signature="));
        assert!(
            headers.iter().any(
                |(name, value)| name.eq_ignore_ascii_case("x-amz-date") && value.ends_with('Z')
            )
        );
    }

    #[test]
    fn oauth_client_credentials_fetches_and_caches_token() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind token server");
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept token request");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut content_length = 0usize;
            let mut auth_header = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("content-length:") {
                    content_length = line.split_once(':').unwrap().1.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth_header = line.split_once(':').unwrap().1.trim().to_owned();
                }
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body);
            assert!(request_line.starts_with("POST /token "), "{request_line}");
            assert!(body.contains("grant_type=client_credentials"), "{body}");
            assert!(auth_header.starts_with("Basic "), "{auth_header}");
            let reply_body = r#"{"access_token":"tok-123","token_type":"Bearer","expires_in":3600,"refresh_token":"ref-1"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply_body.len(),
                reply_body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });
        let mut auth = AuthSpec {
            auth_type: crate::state::AuthType::OAuth2,
            oauth_grant: crate::state::OAuthGrant::ClientCredentials,
            oauth_token_url: format!("http://{addr}/token"),
            oauth_client_id: "client".to_owned(),
            oauth_client_secret: "secret".to_owned(),
            oauth_scope: "read".to_owned(),
            ..AuthSpec::default()
        };
        let settings = AppSettings {
            proxy_mode: crate::state::ProxyMode::None,
            ..AppSettings::default()
        };
        oauth_fetch_client_credentials(&mut auth, &settings).expect("fetch token");
        assert_eq!(auth.oauth_access_token, "tok-123");
        assert_eq!(auth.oauth_refresh_token, "ref-1");
        assert!(auth.oauth_expires_at > now_secs());
        handle.join().unwrap();
        // Cached token is reused without another network call.
        ensure_oauth_token(&mut auth, &settings).expect("cached token valid");
        let request = crate::state::RequestSpec {
            method: crate::state::MethodChoice::Get,
            url: "https://api.test/".to_owned(),
            auth,
            ..crate::state::RequestSpec::default()
        };
        let compiled = request.compile(&[], None).expect("compile oauth");
        assert!(
            compiled
                .headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("authorization")
                    && value == "Bearer tok-123")
        );
    }
}
