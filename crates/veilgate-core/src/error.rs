use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum GatewayError {
    #[error("{0}")]
    Configuration(String),
    #[error("{0}")]
    InvalidChatRequest(String),
    #[error("{0}")]
    RequestTooLarge(String),
    #[error("{0}")]
    PrivacyRedaction(String),
    #[error("{0}")]
    ModelNotFound(String),
    #[error("{0}")]
    PolicyViolation(String),
    #[error("{0}")]
    ProviderUnavailable(String),
    #[error("{0}")]
    ProviderTimeout(String),
    #[error("{message}")]
    ProviderRequest {
        message: String,
        status_code: Option<u16>,
    },
    #[error("{message}")]
    ProviderOutage {
        message: String,
        status_code: Option<u16>,
    },
    #[error("{0}")]
    Unexpected(String),
}

impl GatewayError {
    pub fn status_code(&self) -> Option<u16> {
        match self {
            Self::ProviderRequest { status_code, .. }
            | Self::ProviderOutage { status_code, .. } => *status_code,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_code_only_on_provider_errors() {
        let outage = GatewayError::ProviderOutage {
            message: "x".into(),
            status_code: Some(503),
        };
        assert_eq!(outage.status_code(), Some(503));
        assert_eq!(
            GatewayError::ProviderTimeout("t".into()).status_code(),
            None
        );
    }
}
