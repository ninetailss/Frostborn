use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use igd_next::{PortMappingProtocol, SearchOptions};

use crate::error::AppError;

const LEASE_SECONDS: u32 = 3600;
const MAX_ALTERNATIVE_PORTS: u16 = 20;
const MAPPING_DESCRIPTION: &str = "Frostborn P2P";

#[derive(Clone)]
pub struct UpnpMapping {
    pub gateway: igd_next::Gateway,
    pub external_ip: IpAddr,
    pub external_port: u16,
    pub local_addr: SocketAddr,
    pub local_port: u16,
}

impl std::fmt::Debug for UpnpMapping {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UpnpMapping")
            .field("external_ip", &self.external_ip)
            .field("external_port", &self.external_port)
            .field("local_addr", &self.local_addr)
            .field("local_port", &self.local_port)
            .finish()
    }
}

fn upnp_error(message: impl Into<String>, details: impl Into<String>) -> AppError {
    AppError::coded_details("P2P_UPNP_FAILED", message, details)
}

/// Публичный IP: исключаем приватные, loopback, link-local, CGNAT и зарезервированные диапазоны.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_documentation()
    {
        return false;
    }
    // 100.64.0.0/10 — CGNAT (RFC 6598).
    if octets[0] == 100 && (octets[1] & 0xC0) == 64 {
        return false;
    }
    // 192.0.0.0/24, 198.18.0.0/15, 240.0.0.0/4 — служебные/зарезервированные.
    if (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 198 && (octets[1] & 0xFE) == 18)
        || octets[0] >= 240
    {
        return false;
    }
    true
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let segments = ip.segments();
    // fc00::/7 (unique local) и fe80::/10 (link-local).
    if (segments[0] & 0xFE00) == 0xFC00 || (segments[0] & 0xFFC0) == 0xFE80 {
        return false;
    }
    true
}

pub fn mapping_authority(external_ip: IpAddr, external_port: u16) -> String {
    match external_ip {
        IpAddr::V4(ip) => format!("{ip}:{external_port}"),
        IpAddr::V6(ip) => format!("[{ip}]:{external_port}"),
    }
}

fn local_ipv4_for_gateway(gateway_addr: SocketAddr) -> Result<Ipv4Addr, AppError> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|err| upnp_error("Не удалось создать локальный сокет для UPnP.", err.to_string()))?;
    // UDP connect не отправляет пакеты, но выбирает исходящий интерфейс по таблице маршрутизации.
    socket
        .connect(gateway_addr)
        .map_err(|err| upnp_error("Не удалось определить локальный интерфейс для UPnP.", err.to_string()))?;
    let local = socket
        .local_addr()
        .map_err(|err| upnp_error("Не удалось получить локальный адрес для UPnP.", err.to_string()))?;
    match local.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Ok(ip),
        other => Err(upnp_error(
            "Локальный адрес для UPnP не является корректным IPv4.",
            other.to_string(),
        )),
    }
}

fn search_and_map(local_port: u16) -> Result<UpnpMapping, AppError> {
    let mut options = SearchOptions::default();
    options.timeout = Some(Duration::from_secs(4));
    options.single_search_timeout = Some(Duration::from_secs(2));
    let gateway = igd_next::search_gateway(options)
        .map_err(|err| upnp_error("Шлюз UPnP не найден в локальной сети.", err.to_string()))?;
    let external_ip = gateway
        .get_external_ip()
        .map_err(|err| upnp_error("Не удалось получить внешний IP от шлюза UPnP.", err.to_string()))?;
    if !is_public_ip(external_ip) {
        return Err(upnp_error(
            "Внешний IP шлюза не является публичным (CGNAT/двойной NAT).",
            external_ip.to_string(),
        ));
    }
    let local_ip = local_ipv4_for_gateway(gateway.addr)?;
    let local_addr = SocketAddr::new(IpAddr::V4(local_ip), local_port);
    let mut last_error = String::new();
    for offset in 0..=MAX_ALTERNATIVE_PORTS {
        let Some(external_port) = local_port.checked_add(offset) else {
            break;
        };
        match gateway.add_port(
            PortMappingProtocol::TCP,
            external_port,
            local_addr,
            LEASE_SECONDS,
            MAPPING_DESCRIPTION,
        ) {
            Ok(()) => {
                return Ok(UpnpMapping {
                    gateway,
                    external_ip,
                    external_port,
                    local_addr,
                    local_port,
                });
            }
            Err(err) => {
                last_error = err.to_string();
            }
        }
    }
    Err(upnp_error(
        "Не удалось создать TCP-маппинг порта на шлюзе UPnP.",
        last_error,
    ))
}

/// Пытается создать TCP-маппинг на шлюзе UPnP. Вызывается в spawn_blocking (синхронный IGD-клиент).
pub async fn try_map(local_port: u16) -> Result<UpnpMapping, AppError> {
    tokio::task::spawn_blocking(move || search_and_map(local_port))
        .await
        .map_err(|err| upnp_error("Ошибка задачи UPnP.", err.to_string()))?
}

pub async fn remove_mapping(mapping: UpnpMapping) {
    let _ = tokio::time::timeout(
        Duration::from_secs(6),
        tokio::task::spawn_blocking(move || {
            let _ = mapping
                .gateway
                .remove_port(PortMappingProtocol::TCP, mapping.external_port);
        }),
    )
    .await;
}

pub fn remove_mapping_sync(mapping: UpnpMapping) {
    let _ = mapping
        .gateway
        .remove_port(PortMappingProtocol::TCP, mapping.external_port);
}

/// Продлевает lease маппинга (вызывается периодически, пока хост онлайн).
pub async fn renew_mapping(mapping: &UpnpMapping) -> Result<(), AppError> {
    let gateway = mapping.gateway.clone();
    let external_port = mapping.external_port;
    let local_addr = mapping.local_addr;
    tokio::task::spawn_blocking(move || {
        gateway.add_port(
            PortMappingProtocol::TCP,
            external_port,
            local_addr,
            LEASE_SECONDS,
            MAPPING_DESCRIPTION,
        )
    })
    .await
    .map_err(|err| upnp_error("Ошибка задачи продления UPnP.", err.to_string()))?
    .map_err(|err| upnp_error("Не удалось продлить UPnP-маппинг.", err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_public_and_private_addresses() {
        assert!(is_public_ip("203.0.113.10".parse().unwrap()) == false); // documentation range TEST-NET-3
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_public_ip("192.168.1.10".parse().unwrap()));
        assert!(!is_public_ip("10.0.0.5".parse().unwrap()));
        assert!(!is_public_ip("172.16.0.1".parse().unwrap()));
        assert!(!is_public_ip("127.0.0.1".parse().unwrap()));
        assert!(!is_public_ip("169.254.1.1".parse().unwrap()));
        assert!(!is_public_ip("100.64.10.20".parse().unwrap()));
        assert!(!is_public_ip("100.127.255.254".parse().unwrap()));
        assert!(is_public_ip("100.128.0.1".parse().unwrap()));
        assert!(!is_public_ip("::1".parse().unwrap()));
        assert!(!is_public_ip("fe80::1".parse().unwrap()));
        assert!(!is_public_ip("fd00::1".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
        assert_eq!(
            mapping_authority("203.0.113.10".parse().unwrap(), 25565),
            "203.0.113.10:25565"
        );
        assert_eq!(
            mapping_authority("2606:4700::1".parse().unwrap(), 25565),
            "[2606:4700::1]:25565"
        );
    }
}
