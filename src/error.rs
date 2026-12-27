use std::fmt;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum BolisError {
    #[error("{0}")]
    Config(String),
    #[error("{0}")]
    Io(String),
    #[error("{0}")]
    ResourceBound(String),
    #[error("{0}")]
    PathEscape(String),
    #[error("{0}")]
    Validation(String),
}

impl BolisError {
    pub fn exit_code(&self) -> i32 {
        match self {
            BolisError::Config(_)
            | BolisError::Io(_)
            | BolisError::ResourceBound(_)
            | BolisError::PathEscape(_) => 2,
            BolisError::Validation(_) => 1,
        }
    }
}

impl From<std::io::Error> for BolisError {
    fn from(err: std::io::Error) -> Self {
        BolisError::Io(err.to_string())
    }
}

pub type Result<T> = std::result::Result<T, BolisError>;

pub fn config(msg: impl fmt::Display) -> BolisError {
    BolisError::Config(msg.to_string())
}

pub fn io(msg: impl fmt::Display) -> BolisError {
    BolisError::Io(msg.to_string())
}

pub fn bound(msg: impl fmt::Display) -> BolisError {
    BolisError::ResourceBound(msg.to_string())
}

pub fn escape(msg: impl fmt::Display) -> BolisError {
    BolisError::PathEscape(msg.to_string())
}

pub fn validation(msg: impl fmt::Display) -> BolisError {
    BolisError::Validation(msg.to_string())
}
