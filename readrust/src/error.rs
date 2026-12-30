use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Ошибка сети: {0}")]
    Network(#[from] reqwest::Error),

    #[error("Ошибка базы данных: {0}")]
    Database(String),

    #[error("Ошибка сериализации данных: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Некорректный запрос: {0}")]
    BadRequest(String),

    #[error("Не найдено: {0}")]
    NotFound(String),

    #[allow(dead_code)]
    #[error("Ошибка внешнего провайдера: {0}")]
    Provider(String),

    #[error("Ошибка источника: {0}")]
    Upstream(String),

    #[allow(dead_code)]
    #[error("Внутренняя ошибка: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Network(_) | AppError::Provider(_) | AppError::Upstream(_) => {
                StatusCode::BAD_GATEWAY
            }
            AppError::Database(_) | AppError::Serialization(_) | AppError::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };

        let body = Json(json!({
            "error": true,
            "message": self.to_string(),
        }));

        (status, body).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
