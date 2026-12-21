use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;

use crate::error::AppError;

pub const CODE_PREFIX: &str = "fb1_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareTarget {
    pub base_url: String,
    pub share_url: String,
    pub token: String,
    pub manifest_url: String,
}

fn invalid_code(details: impl Into<String>) -> AppError {
    AppError::coded_details(
        "P2P_INVALID_CODE",
        "Похоже, ссылка или код скопированы не полностью. Скопируйте приглашение целиком или попросите другое.",
        details,
    )
}

fn is_valid_token(token: &str) -> bool {
    (8..=128).contains(&token.len())
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Разбирает и нормализует прямую ссылку или код `fb1_...`.
pub fn parse_share_input(raw: &str) -> Result<ShareTarget, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid_code("пустой ввод"));
    }
    let url_text = if let Some(encoded) = trimmed.strip_prefix(CODE_PREFIX) {
        if encoded.is_empty() {
            return Err(invalid_code("пустой код после префикса"));
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded.trim_end_matches('='))
            .map_err(|_| invalid_code("код не является корректным base64url"))?;
        String::from_utf8(bytes).map_err(|_| invalid_code("код не содержит корректный URL"))?
    } else {
        trimmed.to_string()
    };
    parse_share_url(&url_text)
}

pub fn parse_share_url(raw: &str) -> Result<ShareTarget, AppError> {
    let url = url::Url::parse(raw.trim()).map_err(|_| invalid_code("некорректный URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid_code("разрешены только схемы http и https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid_code("логин и пароль в URL запрещены"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid_code("параметры и фрагменты в ссылке не допускаются"));
    }
    let host = url.host_str().ok_or_else(|| invalid_code("в URL отсутствует хост"))?;
    if host.is_empty() {
        return Err(invalid_code("пустой хост"));
    }
    let port = url.port();
    let path = url.path();
    let trimmed_path = path.trim_end_matches('/');
    let mut segments = trimmed_path.split('/');
    if segments.next() != Some("") || segments.next() != Some("s") {
        return Err(invalid_code("путь должен иметь вид /s/<токен>/"));
    }
    let token = segments.next().unwrap_or("");
    if segments.next().is_some() || !is_valid_token(token) {
        return Err(invalid_code("некорректный токен сессии в пути"));
    }
    let base_url = match port {
        Some(port) => format!("{}://{}:{}", url.scheme(), host, port),
        None => format!("{}://{}", url.scheme(), host),
    };
    let share_url = format!("{base_url}/s/{token}/");
    let manifest_url = format!("{share_url}manifest.json");
    Ok(ShareTarget {
        base_url,
        share_url,
        token: token.to_string(),
        manifest_url,
    })
}

/// Кодирует нормализованную share-ссылку в код `fb1_...`.
pub fn encode_share_code(share_url: &str) -> Result<String, AppError> {
    let target = parse_share_url(share_url)?;
    Ok(format!(
        "{CODE_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(target.share_url.as_bytes())
    ))
}

pub fn percent_encode_component(component: &str) -> String {
    let mut out = String::with_capacity(component.len());
    for byte in component.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// URL файла в раздаче: каждый сегмент пути кодируется отдельно, `/` сохраняется.
pub fn file_url(target: &ShareTarget, relative_path: &str) -> String {
    let encoded = relative_path
        .split('/')
        .map(percent_encode_component)
        .collect::<Vec<_>>()
        .join("/");
    format!("{}/s/{}/files/{}", target.base_url, target.token, encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_share_links() {
        let target = parse_share_url("https://frost-tunnel.trycloudflare.com/s/abcd1234efgh5678").expect("url");
        assert_eq!(target.token, "abcd1234efgh5678");
        assert_eq!(
            target.share_url,
            "https://frost-tunnel.trycloudflare.com/s/abcd1234efgh5678/"
        );
        let code = encode_share_code(&target.share_url).expect("code");
        assert!(code.starts_with("fb1_"));
        let decoded = parse_share_input(&format!("  {code}  ")).expect("decode");
        assert_eq!(decoded, target);
        assert_eq!(
            decoded.manifest_url,
            "https://frost-tunnel.trycloudflare.com/s/abcd1234efgh5678/manifest.json"
        );
        assert_eq!(
            file_url(&decoded, "mods/my mod+1.jar"),
            "https://frost-tunnel.trycloudflare.com/s/abcd1234efgh5678/files/mods/my%20mod%2B1.jar"
        );

        let http_target = parse_share_url("http://203.0.113.5:12345/s/token_12345").expect("http");
        assert_eq!(http_target.share_url, "http://203.0.113.5:12345/s/token_12345/");
    }

    #[test]
    fn rejects_invalid_codes_and_links() {
        for bad in [
            "",
            "fb1_",
            "fb1_!!!not-base64!!!",
            "ftp://example.com/s/abcd1234/",
            "https://user:pass@example.com/s/abcd1234/",
            "https://example.com/short",
            "https://example.com/s/abcd1234/extra",
            "https://example.com/s/ab/",
            "https://example.com/s/abcd1234/?x=1",
            "https://example.com/s/abcd1234/#frag",
            "not a url",
        ] {
            let err = parse_share_input(bad).expect_err(&format!("must reject {bad}"));
            assert_eq!(err.code(), "P2P_INVALID_CODE");
        }
        // Валидный base64, но не URL.
        let encoded = URL_SAFE_NO_PAD.encode(b"hello world");
        assert_eq!(
            parse_share_input(&format!("fb1_{encoded}")).unwrap_err().code(),
            "P2P_INVALID_CODE"
        );
    }
}
