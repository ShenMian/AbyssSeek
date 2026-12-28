use std::fmt;

use crate::domain::types::{ApiErrorKind, ReplyError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ApiErrorKind,
    pub message: String,
    pub status: Option<u16>,
}

impl ApiError {
    pub fn new(kind: ApiErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
        }
    }

    pub fn http(status: u16, message: impl Into<String>) -> Self {
        Self {
            kind: ApiErrorKind::Http,
            message: message.into(),
            status: Some(status),
        }
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ApiErrorKind::Network, message)
    }

    pub fn interrupted() -> Self {
        Self::new(ApiErrorKind::Interrupted, "")
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Self::new(ApiErrorKind::Protocol, message)
    }

    pub fn stream(message: impl Into<String>) -> Self {
        Self::new(ApiErrorKind::Stream, message)
    }

    pub fn to_reply_error(&self) -> ReplyError {
        ReplyError {
            kind: self.kind,
            message: self.message.clone(),
            status: self.status,
            local_key: None,
            local_param: None,
            retryable: None,
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "{:?}", self.kind)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for ApiError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiCondition {
    Unauthorized,
    InsufficientBalance,
    TooLarge,
    RateLimited,
    ServerBusy,
    Network,
    Other,
}

pub fn classify_status(status: Option<u16>) -> ApiCondition {
    match status {
        Some(401) => ApiCondition::Unauthorized,
        Some(402) => ApiCondition::InsufficientBalance,
        Some(413) => ApiCondition::TooLarge,
        Some(429) => ApiCondition::RateLimited,
        Some(code) if code >= 500 => ApiCondition::ServerBusy,
        _ => ApiCondition::Other,
    }
}

pub fn classify_api_error(error: &ApiError) -> ApiCondition {
    if error.status.is_none() {
        return if error.kind == ApiErrorKind::Network {
            ApiCondition::Network
        } else {
            ApiCondition::Other
        };
    }
    classify_status(error.status)
}

pub fn is_retryable_api_error(error: &ApiError) -> bool {
    matches!(
        classify_api_error(error),
        ApiCondition::Network | ApiCondition::RateLimited | ApiCondition::ServerBusy
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileErrorCode {
    FileIdMissing,
    FileDataMissing,
    InvalidFileId,
}

pub fn get_file_error_code(error: &ApiError) -> Option<FileErrorCode> {
    if error.status != Some(400) {
        return None;
    }
    let message = error.message.to_ascii_lowercase();
    if message.contains("file_ids do not exist or are not created under your account") {
        Some(FileErrorCode::FileIdMissing)
    } else if message.contains("file data not found for file_id") {
        Some(FileErrorCode::FileDataMissing)
    } else if message.contains(".source.file_id: invalid file_id") {
        Some(FileErrorCode::InvalidFileId)
    } else {
        None
    }
}

pub fn extract_file_ids(message: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = message;
    while let Some(start) = rest.find("file-api-") {
        let tail = &rest[start..];
        let end = tail
            .char_indices()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '_'))
            .map(|(i, _)| i)
            .unwrap_or(tail.len());
        let slice = &tail[..end];
        if !ids.iter().any(|existing| existing == slice) {
            ids.push(slice.to_owned());
        }
        rest = &tail[end..];
    }
    ids
}

pub fn describe_upload_error(error: &ApiError) -> &'static str {
    if classify_api_error(error) == ApiCondition::ServerBusy {
        return "upload.server.busy";
    }
    if error.status == Some(400) {
        let message = error.message.to_ascii_lowercase();
        let parse_failed = message.contains("you have uploaded an unsupported")
            || message.contains("you have uploaded an invalid")
            || message.contains("the image is too large to process")
            || message.contains("password-protected")
            || message.contains("failed to recognize the file");
        if parse_failed {
            return "upload.parse.failed";
        }
    }
    "upload.file.status.failed"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_file_ids() {
        assert_eq!(
            extract_file_ids("bad file-api-abc-123 and file-api-abc-123 plus file-api-x_y"),
            vec!["file-api-abc-123", "file-api-x_y"]
        );
        assert!(extract_file_ids("no ids here").is_empty());
        assert_eq!(
            extract_file_ids("trailing file-api-abc"),
            vec!["file-api-abc"]
        );
    }

    #[test]
    fn classifies_statuses_and_retryable_errors() {
        assert_eq!(classify_status(Some(401)), ApiCondition::Unauthorized);
        assert_eq!(classify_status(Some(402)), ApiCondition::InsufficientBalance);
        assert_eq!(classify_status(Some(413)), ApiCondition::TooLarge);
        assert_eq!(classify_status(Some(429)), ApiCondition::RateLimited);
        assert_eq!(classify_status(Some(500)), ApiCondition::ServerBusy);
        assert_eq!(classify_status(Some(503)), ApiCondition::ServerBusy);
        assert_eq!(classify_status(Some(400)), ApiCondition::Other);
        assert_eq!(classify_status(None), ApiCondition::Other);

        assert_eq!(
            classify_api_error(&ApiError::network("offline")),
            ApiCondition::Network
        );
        assert_eq!(
            classify_api_error(&ApiError::protocol("bad")),
            ApiCondition::Other
        );
        assert_eq!(
            classify_api_error(&ApiError::http(429, "slow down")),
            ApiCondition::RateLimited
        );

        assert!(is_retryable_api_error(&ApiError::network("offline")));
        assert!(is_retryable_api_error(&ApiError::http(429, "slow down")));
        assert!(is_retryable_api_error(&ApiError::http(502, "bad gateway")));
        assert!(!is_retryable_api_error(&ApiError::http(400, "bad")));
        assert!(!is_retryable_api_error(&ApiError::http(401, "no")));
        assert!(!is_retryable_api_error(&ApiError::protocol("bad")));
    }

    #[test]
    fn recognizes_file_error_codes_only_on_http_400() {
        let missing = ApiError::http(
            400,
            "file_ids do not exist or are not created under your account: file-api-1",
        );
        assert_eq!(get_file_error_code(&missing), Some(FileErrorCode::FileIdMissing));
        assert_eq!(
            get_file_error_code(&ApiError::http(400, "File data not found for file_id: x")),
            Some(FileErrorCode::FileDataMissing)
        );
        assert_eq!(
            get_file_error_code(&ApiError::http(400, "messages.0.content.1.source.file_id: invalid file_id")),
            Some(FileErrorCode::InvalidFileId)
        );
        assert_eq!(get_file_error_code(&ApiError::http(400, "other")), None);
        assert_eq!(
            get_file_error_code(&ApiError::http(500, "file data not found for file_id")),
            None
        );
        assert_eq!(
            get_file_error_code(&ApiError {
                status: None,
                ..ApiError::network("file data not found for file_id")
            }),
            None
        );
    }

    #[test]
    fn describes_upload_errors() {
        assert_eq!(
            describe_upload_error(&ApiError::http(503, "busy")),
            "upload.server.busy"
        );
        for message in [
            "You have uploaded an unsupported file",
            "You have uploaded an invalid file",
            "The image is too large to process",
            "password-protected document",
            "Failed to recognize the file",
        ] {
            assert_eq!(
                describe_upload_error(&ApiError::http(400, message)),
                "upload.parse.failed",
                "{message}"
            );
        }
        assert_eq!(
            describe_upload_error(&ApiError::http(400, "other bad request")),
            "upload.file.status.failed"
        );
        assert_eq!(
            describe_upload_error(&ApiError::http(401, "unauthorized")),
            "upload.file.status.failed"
        );
        assert_eq!(
            describe_upload_error(&ApiError::network("offline")),
            "upload.file.status.failed"
        );
    }

    #[test]
    fn formats_errors_and_maps_to_reply_errors() {
        assert_eq!(format!("{}", ApiError::network("offline")), "offline");
        assert_eq!(format!("{}", ApiError::http(500, "")), "Http");
        let error = ApiError::http(400, "bad");
        let reply = error.to_reply_error();
        assert_eq!(reply.kind, ApiErrorKind::Http);
        assert_eq!(reply.message, "bad");
        assert_eq!(reply.status, Some(400));
        assert_eq!(reply.local_key, None);
        assert_eq!(reply.local_param, None);
        assert_eq!(reply.retryable, None);
    }
}
