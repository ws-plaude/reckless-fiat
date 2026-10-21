mod socket;

use crate::transport::socket::{FeeConnector, FeeResolver, SocksProxy};
use std::{
    io::Read,
    net::{IpAddr, SocketAddr},
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use ureq::{
    tls::{RootCerts, TlsConfig, TlsProvider},
    unversioned::transport::NativeTlsConnector,
    Agent,
};
use url::Url;

pub(crate) const BODY_LIMIT: usize = 1024 * 1024;
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Transport {
    proxy: Option<SocksProxy>,
}

impl Transport {
    pub(crate) fn validate(
        proxy: &str,
        username: &str,
        password: &str,
    ) -> Result<Self, &'static str> {
        if proxy.is_empty() {
            return if username.is_empty() && password.is_empty() {
                Ok(Self { proxy: None })
            } else {
                Err("proxy credentials require a proxy")
            };
        }
        let url = Url::parse(proxy).map_err(|_| "invalid proxy URL")?;
        if !matches!(url.scheme(), "socks5" | "socks5h")
            || url.port().is_none()
            || !matches!(url.path(), "" | "/")
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("proxy must be SOCKS5 with explicit port and separate credentials");
        }
        let ip = url
            .host_str()
            .ok_or("missing proxy address")?
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .map_err(|_| "proxy address must be numeric")?;
        if username.len() > 255
            || password.len() > 255
            || username.is_empty() != password.is_empty()
        {
            return Err("SOCKS5 credentials must each contain 1 to 255 bytes");
        }
        Ok(Self {
            proxy: Some(SocksProxy {
                address: SocketAddr::new(ip, url.port().ok_or("missing proxy port")?),
                username: username.to_owned(),
                password: password.to_owned(),
            }),
        })
    }

    pub(crate) fn client(&self, cancel: Arc<AtomicBool>) -> Agent {
        let config = Agent::config_builder()
            .proxy(None)
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_global(Some(REQUEST_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .max_idle_connections(0)
            .user_agent("silent-fiat/0.1.0")
            .build();
        Agent::with_parts(
            config,
            FeeConnector {
                proxy: self.proxy.clone(),
                cancel: cancel.clone(),
                tls: NativeTlsConnector::default(),
            },
            FeeResolver {
                proxy: self.proxy.as_ref().map(|proxy| proxy.address),
                cancel,
            },
        )
    }
}

pub(crate) fn fetch(client: &Agent, url: &str) -> Result<Vec<u8>, &'static str> {
    let mut response = client
        .get(url)
        .call()
        .map_err(|_| "source request failed")?;
    if !response.status().is_success() {
        return Err("source returned unsuccessful status");
    }
    if !response.headers().contains_key("content-encoding")
        && response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|size| size > BODY_LIMIT as u64)
    {
        return Err("source response exceeds size limit");
    }
    let mut body = Vec::new();
    // Cap decoded bytes, not only the compressed Content-Length.
    response
        .body_mut()
        .as_reader()
        .take((BODY_LIMIT + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| "source response interrupted")?;
    if body.len() > BODY_LIMIT {
        return Err("source response exceeds size limit");
    }
    Ok(body)
}

#[cfg(test)]
pub(crate) mod tests;
