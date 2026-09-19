use std::io::Cursor;

use tiny_http::Response;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("not found")]
    NotFound,
    #[error("payment required: {0}")]
    PaymentRequired(String),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    fn status_code(&self) -> u16 {
        match self {
            AppError::BadRequest(_) => 400,
            AppError::Unauthorized(_) => 401,
            AppError::NotFound => 404,
            AppError::PaymentRequired(_) => 402,
            AppError::Database(_) | AppError::Internal(_) => 500,
        }
    }

    /// Renders this error as an HTTP response, logging it first so failures
    /// on unattended endpoints (webhooks, OAuth callback) aren't silent.
    /// CORS headers are applied by router.rs's apply_cors, centrally, for
    /// every response (success or error) -- not added here.
    pub fn into_response(self) -> Response<Cursor<Vec<u8>>> {
        // 401s on /app/* are an expected condition, not a fault: the dashboard
        // polls before App Bridge mints a token, or from outside Admin where
        // no token exists. It handles them by showing preview mode. Log at
        // debug so real failures (5xx, HMAC, DB) stay visible in the WARN
        // stream.
        match &self {
            AppError::Unauthorized(_) => tracing::debug!(error = %self, "request rejected (auth)"),
            _ => tracing::warn!(error = %self, "request failed"),
        }
        let status = self.status_code();
        Response::from_string(self.to_string()).with_status_code(status)
    }
}
