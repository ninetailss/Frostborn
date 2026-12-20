use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use thiserror::Error;

/// Единый тип ошибок, возвращаемый во frontend из Tauri-команд.
/// Сериализуется в `{ code, message, details? }`.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    InvalidInput(String),

    #[error("{0}")]
    InstanceNotFound(String),

    #[error("{0}")]
    AccountNotFound(String),

    #[error("{0}")]
    TaskNotFound(String),

    #[error("{message}")]
    ConfigIo {
        message: String,
        details: Option<String>,
    },

    #[error("{message}")]
    StorageIo {
        message: String,
        details: Option<String>,
    },

    /// Ошибка с произвольным стабильным кодом домена (JAVA_*, AUTH_*, P2P_* и т.д.).
    #[error("{message}")]
    Coded {
        code: &'static str,
        message: String,
        details: Option<String>,
    },

    #[error("{0}")]
    Internal(String),
}

impl AppError {
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput(message.into())
    }

    pub fn instance_not_found() -> Self {
        Self::InstanceNotFound("Сборка не найдена. Возможно, она была удалена.".to_string())
    }

    pub fn account_not_found() -> Self {
        Self::AccountNotFound("Аккаунт не найден. Обновите список аккаунтов.".to_string())
    }

    pub fn task_not_found() -> Self {
        Self::TaskNotFound("Активная задача не найдена или уже завершена.".to_string())
    }

    pub fn config_io(message: impl Into<String>, details: Option<String>) -> Self {
        Self::ConfigIo {
            message: message.into(),
            details,
        }
    }

    pub fn storage_io(message: impl Into<String>, details: Option<String>) -> Self {
        Self::StorageIo {
            message: message.into(),
            details,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    pub fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Self::Coded {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn coded_details(
        code: &'static str,
        message: impl Into<String>,
        details: impl Into<String>,
    ) -> Self {
        Self::Coded {
            code,
            message: message.into(),
            details: Some(details.into()),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "INVALID_INPUT",
            Self::InstanceNotFound(_) => "INSTANCE_NOT_FOUND",
            Self::AccountNotFound(_) => "ACCOUNT_NOT_FOUND",
            Self::TaskNotFound(_) => "TASK_NOT_FOUND",
            Self::ConfigIo { .. } => "CONFIG_IO",
            Self::StorageIo { .. } => "STORAGE_IO",
            Self::Coded { code, .. } => code,
            Self::Internal(_) => "INTERNAL",
        }
    }

    pub fn details(&self) -> Option<&str> {
        match self {
            Self::ConfigIo { details, .. }
            | Self::StorageIo { details, .. }
            | Self::Coded { details, .. } => details.as_deref(),
            _ => None,
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let details = self.details();
        let mut state = serializer.serialize_struct("AppError", 2 + usize::from(details.is_some()))?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        if let Some(details) = details {
            state.serialize_field("details", details)?;
        }
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_contract_shape() {
        let error = AppError::invalid_input("Плохой ввод");
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(value["code"], "INVALID_INPUT");
        assert_eq!(value["message"], "Плохой ввод");
        assert!(value.get("details").is_none());
    }

    #[test]
    fn serializes_details_when_present() {
        let error = AppError::config_io("Ошибка config.json", Some("invalid JSON".to_string()));
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(value["code"], "CONFIG_IO");
        assert_eq!(value["details"], "invalid JSON");
    }

    #[test]
    fn serializes_coded_error() {
        let error = AppError::coded_details("JAVA_NOT_FOUND", "Нет Java", "Установите Temurin");
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(value["code"], "JAVA_NOT_FOUND");
        assert_eq!(value["message"], "Нет Java");
        assert_eq!(value["details"], "Установите Temurin");
    }
}
