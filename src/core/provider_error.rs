//! Classify provider failures once while retaining the original diagnostic.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderErrorKind {
    Billing,
    RateLimited,
    BadRequest,
    ServerOrNetwork,
    Other,
}

#[derive(Debug, Clone)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    pub code: Option<String>,
    pub detail: String,
}

pub fn is_rate_limited(error: &str) -> bool {
    error.contains("429") || error.contains("Too Many Requests")
}

fn provider_error_field(error: &str, field: &str) -> Option<String> {
    let start = error.find('{')?;
    let body: serde_json::Value = serde_json::from_str(&error[start..]).ok()?;
    let code = body.get("error")?.get(field)?.as_str()?;
    if code.is_empty()
        || code.len() > 80
        || !code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some(code.to_ascii_lowercase())
}

pub(crate) fn provider_error_code(error: &str) -> Option<String> {
    provider_error_field(error, "code").or_else(|| provider_error_field(error, "type"))
}

pub(crate) fn is_billing_quota_error(code: &str) -> bool {
    matches!(
        code,
        "insufficient_quota"
            | "credit_balance_exhausted"
            | "billing_hard_limit_reached"
            | "organization_usage_limit_exceeded"
            | "organization_spend_limit_exceeded"
            | "project_spend_limit_exceeded"
            | "api_key_spend_limit_exceeded"
    )
}

impl From<String> for ProviderError {
    fn from(detail: String) -> Self {
        let code = provider_error_code(&detail);
        let error_type = provider_error_field(&detail, "type");
        let kind = if code.as_deref().is_some_and(is_billing_quota_error)
            || error_type.as_deref().is_some_and(is_billing_quota_error)
        {
            ProviderErrorKind::Billing
        } else if is_rate_limited(&detail) {
            ProviderErrorKind::RateLimited
        } else if detail.contains("400") || detail.contains("parse") || detail.contains("invalid") {
            ProviderErrorKind::BadRequest
        } else if detail.contains("500")
            || detail.contains("502")
            || detail.contains("503")
            || detail.contains("timeout")
        {
            ProviderErrorKind::ServerOrNetwork
        } else {
            ProviderErrorKind::Other
        };
        Self { kind, code, detail }
    }
}

impl From<&str> for ProviderError {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_quota_before_rate_limit_and_retains_details() {
        let raw = r#"429 {"error":{"code":null,"type":"insufficient_quota"}}"#;
        let error = ProviderError::from(raw);
        assert_eq!(error.kind, ProviderErrorKind::Billing);
        assert_eq!(error.code.as_deref(), Some("insufficient_quota"));
        assert_eq!(error.detail, raw);
        assert_eq!(
            ProviderError::from("HTTP 429").kind,
            ProviderErrorKind::RateLimited
        );
        assert_eq!(
            ProviderError::from("invalid request 400").kind,
            ProviderErrorKind::BadRequest
        );
        assert_eq!(
            ProviderError::from("timeout").kind,
            ProviderErrorKind::ServerOrNetwork
        );
    }
}
