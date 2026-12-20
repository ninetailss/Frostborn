//! P2P-раздача сборок: axum-сервер хоста, UPnP, Cloudflare Quick Tunnel, код подключения и клиент синхронизации.

pub mod client;
pub mod code;
pub mod commands;
pub mod host;
pub mod tunnel;
pub mod upnp;
