use reqwest::{redirect::Policy, Client, Proxy, Url};
use std::{net::IpAddr, time::Duration};

pub(crate) const BODY_LIMIT: usize = 1024 * 1024;
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Transport {
    proxy: Option<Proxy>,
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
        let mut url = Url::parse(proxy).map_err(|_| "invalid proxy URL")?;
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
        url.host_str()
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
        url.set_scheme("socks5h")
            .map_err(|_| "invalid proxy scheme")?;
        let mut proxy = Proxy::all(url).map_err(|_| "invalid SOCKS5 proxy")?;
        if !username.is_empty() {
            proxy = proxy.basic_auth(username, password);
        }
        Ok(Self { proxy: Some(proxy) })
    }

    pub(crate) fn client(&self) -> Result<Client, &'static str> {
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_max_idle_per_host(0)
            .user_agent("silent-fiat/0.1.0");
        if let Some(proxy) = &self.proxy {
            builder = builder.proxy(proxy.clone());
        }
        builder
            .build()
            .map_err(|_| "could not initialize fiat transport")
    }
}

pub(crate) async fn fetch(client: &Client, url: &str) -> Result<Vec<u8>, &'static str> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "source request failed")?;
    if !response.status().is_success() {
        return Err("source returned unsuccessful status");
    }
    if response
        .content_length()
        .is_some_and(|size| size > BODY_LIMIT as u64)
    {
        return Err("source response exceeds size limit");
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "source response interrupted")?
    {
        if chunk.len() > BODY_LIMIT - body.len() {
            return Err("source response exceeds size limit");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests;
