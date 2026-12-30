use jellyrust_core::{
    ApiErrorBody, ApiKeyDto, ArtworkRefreshResult, AuthResponse, AuthenticateRequest,
    CreateApiKeyRequest, CreateLibraryRequest, IptvChannelsResponse, IptvHealthCheckResponse,
    ItemsResponse, LibraryDto, MediaItemDto, PlaybackInfoDto, PlaybackProgressDto,
    PlaybackProgressRequest, PublicSystemInfo, RegisterRequest, ScanReport, SeasonDto,
    SeriesDetailDto, SeriesListResponse, StreamMode, StreamUrls, SubtitleUrlDto, UserDto,
};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("Network request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Server returned {status}: {message}")]
    Api { status: StatusCode, message: String },
    #[error("Not authenticated; call authenticate() or set_token() first")]
    Unauthenticated,
}

#[derive(Debug, Clone)]
pub struct JellyRustClient {
    base_url: String,
    token: Option<String>,
    http: Client,
}

impl JellyRustClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        let http = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(25))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            base_url,
            token: None,
            http,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token;
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn apply_auth(&self, builder: RequestBuilder) -> RequestBuilder {
        if let Some(tok) = &self.token {
            builder
                .bearer_auth(tok)
                .header("X-Emby-Token", tok.as_str())
        } else {
            builder
        }
    }

    async fn parse_response<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T, ClientError> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp.json::<T>().await?);
        }
        let message = match resp.json::<ApiErrorBody>().await {
            Ok(body) => format!("{}: {}", body.code, body.message),
            Err(_) => status.to_string(),
        };
        Err(ClientError::Api { status, message })
    }

    pub async fn public_info(&self) -> Result<PublicSystemInfo, ClientError> {
        let resp = self.http.get(self.url("/System/Info/Public")).send().await?;
        Self::parse_response(resp).await
    }

    pub async fn register(
        &mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<AuthResponse, ClientError> {
        let payload = RegisterRequest {
            username: username.into(),
            password: password.into(),
        };
        let resp = self
            .http
            .post(self.url("/Users/Register"))
            .json(&payload)
            .send()
            .await?;
        let auth: AuthResponse = Self::parse_response(resp).await?;
        self.token = Some(auth.access_token.clone());
        Ok(auth)
    }

    pub async fn authenticate(
        &mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<AuthResponse, ClientError> {
        let payload = AuthenticateRequest {
            username: username.into(),
            password: password.into(),
        };
        let resp = self
            .http
            .post(self.url("/Users/AuthenticateByName"))
            .json(&payload)
            .send()
            .await?;
        let auth: AuthResponse = Self::parse_response(resp).await?;
        self.token = Some(auth.access_token.clone());
        Ok(auth)
    }

    pub async fn me(&self) -> Result<UserDto, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url("/Users/Me")))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn list_users(&self) -> Result<Vec<UserDto>, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url("/Users")))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn create_user(
        &self,
        req: &jellyrust_core::CreateUserRequest,
    ) -> Result<UserDto, ClientError> {
        let resp = self
            .apply_auth(self.http.post(self.url("/Users")))
            .json(req)
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn update_user(
        &self,
        user_id: &str,
        req: &jellyrust_core::UpdateUserRequest,
    ) -> Result<UserDto, ClientError> {
        let resp = self
            .apply_auth(self.http.put(self.url(&format!("/Users/{user_id}"))))
            .json(req)
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn delete_user(&self, user_id: &str) -> Result<(), ClientError> {
        let resp = self
            .apply_auth(self.http.delete(self.url(&format!("/Users/{user_id}"))))
            .send()
            .await?;
        let status = resp.status();
        if status.is_success() {
            Ok(())
        } else {
            let message = match resp.json::<ApiErrorBody>().await {
                Ok(body) => format!("{}: {}", body.code, body.message),
                Err(_) => status.to_string(),
            };
            Err(ClientError::Api { status, message })
        }
    }

    pub async fn create_api_key(&self, label: impl Into<String>) -> Result<ApiKeyDto, ClientError> {
        let resp = self
            .apply_auth(self.http.post(self.url("/Users/ApiKeys")))
            .json(&CreateApiKeyRequest {
                label: label.into(),
            })
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn list_libraries(&self) -> Result<Vec<LibraryDto>, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url("/Libraries")))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn create_library(&self, req: &CreateLibraryRequest) -> Result<LibraryDto, ClientError> {
        let resp = self
            .apply_auth(self.http.post(self.url("/Libraries")))
            .json(req)
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn scan_library(&self, library_id: &str) -> Result<ScanReport, ClientError> {
        let resp = self
            .apply_auth(
                self.http
                    .post(self.url(&format!("/Libraries/{library_id}/Scan"))),
            )
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn list_items(
        &self,
        library_id: Option<&str>,
        search: Option<&str>,
    ) -> Result<ItemsResponse, ClientError> {
        let mut req = self.apply_auth(self.http.get(self.url("/Items")));
        let mut params = Vec::new();
        if let Some(lib) = library_id {
            params.push(("library_id", lib));
        }
        if let Some(q) = search {
            if !q.trim().is_empty() {
                params.push(("search", q));
            }
        }
        if !params.is_empty() {
            req = req.query(&params);
        }
        let resp = req.send().await?;
        Self::parse_response(resp).await
    }

    pub async fn get_resume_items(&self) -> Result<ItemsResponse, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url("/Items/Resume")))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn get_item(&self, item_id: &str) -> Result<MediaItemDto, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url(&format!("/Items/{item_id}"))))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    // --- TV Shows & Season APIs ---

    pub async fn list_shows(
        &self,
        library_id: Option<&str>,
        search: Option<&str>,
    ) -> Result<SeriesListResponse, ClientError> {
        let mut req = self.apply_auth(self.http.get(self.url("/Shows")));
        let mut params = Vec::new();
        if let Some(lib) = library_id {
            params.push(("library_id", lib));
        }
        if let Some(q) = search {
            if !q.trim().is_empty() {
                params.push(("search", q));
            }
        }
        if !params.is_empty() {
            req = req.query(&params);
        }
        let resp = req.send().await?;
        Self::parse_response(resp).await
    }

    pub async fn get_show_detail(&self, series_id: &str) -> Result<SeriesDetailDto, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url(&format!("/Shows/{series_id}"))))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn get_show_seasons(&self, series_id: &str) -> Result<Vec<SeasonDto>, ClientError> {
        let resp = self
            .apply_auth(
                self.http
                    .get(self.url(&format!("/Shows/{series_id}/Seasons"))),
            )
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn get_season_episodes(
        &self,
        series_id: &str,
        season_number: i32,
    ) -> Result<ItemsResponse, ClientError> {
        let resp = self
            .apply_auth(self.http.get(self.url(&format!(
                "/Shows/{series_id}/Seasons/{season_number}/Episodes"
            ))))
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    // --- Public Artwork & Subtitles ---

    pub async fn refresh_item_artwork(
        &self,
        item_id: &str,
    ) -> Result<ArtworkRefreshResult, ClientError> {
        let resp = self
            .apply_auth(
                self.http
                    .post(self.url(&format!("/Items/{item_id}/Images/Refresh"))),
            )
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn refresh_show_artwork(
        &self,
        series_id: &str,
    ) -> Result<ArtworkRefreshResult, ClientError> {
        let resp = self
            .apply_auth(
                self.http
                    .post(self.url(&format!("/Shows/{series_id}/Images/Refresh"))),
            )
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub fn item_poster_url(&self, item_id: &str) -> String {
        StreamUrls::item_primary_image(&self.base_url, item_id, self.token.as_deref())
    }

    pub fn series_poster_url(&self, series_id: &str) -> String {
        StreamUrls::series_primary_image(&self.base_url, series_id, self.token.as_deref())
    }

    pub async fn fetch_bytes(&self, absolute_or_relative_url: &str) -> Result<Vec<u8>, ClientError> {
        let url = if absolute_or_relative_url.starts_with("http://")
            || absolute_or_relative_url.starts_with("https://")
        {
            absolute_or_relative_url.to_string()
        } else {
            self.url(absolute_or_relative_url)
        };
        let resp = self.apply_auth(self.http.get(url)).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ClientError::Api {
                status,
                message: format!("Failed to download resource ({status})"),
            });
        }
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn fetch_text(&self, absolute_or_relative_url: &str) -> Result<String, ClientError> {
        let bytes = self.fetch_bytes(absolute_or_relative_url).await?;
        Ok(String::from_utf8_lossy(&bytes).to_string())
    }

    pub async fn report_progress(
        &self,
        req: &PlaybackProgressRequest,
    ) -> Result<PlaybackProgressDto, ClientError> {
        let resp = self
            .apply_auth(self.http.post(self.url("/Sessions/Playing/Progress")))
            .json(req)
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn set_subtitle_preference(
        &self,
        item_id: &str,
        preferred_subtitle: Option<&str>,
    ) -> Result<(), ClientError> {
        let body = serde_json::json!({
            "preferred_subtitle": preferred_subtitle,
        });
        let resp = self
            .apply_auth(
                self.http
                    .post(self.url(&format!("/Items/{item_id}/SubtitlePreference"))),
            )
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        if status.is_success() {
            Ok(())
        } else {
            let message = match resp.json::<ApiErrorBody>().await {
                Ok(body) => format!("{}: {}", body.code, body.message),
                Err(_) => status.to_string(),
            };
            Err(ClientError::Api { status, message })
        }
    }

    // --- Live TV (IPTV) APIs ---

    #[allow(clippy::too_many_arguments)]
    pub async fn list_iptv_channels(
        &self,
        library_id: Option<&str>,
        category: Option<&str>,
        country: Option<&str>,
        search: Option<&str>,
        hide_offline: bool,
        online_only: bool,
        limit: i64,
        offset: i64,
    ) -> Result<IptvChannelsResponse, ClientError> {
        let mut req = self.apply_auth(self.http.get(self.url("/Iptv/Channels")));
        let mut params: Vec<(&str, String)> = vec![
            ("limit", limit.to_string()),
            ("offset", offset.to_string()),
        ];
        if let Some(lib) = library_id.filter(|s| !s.trim().is_empty()) {
            params.push(("library_id", lib.trim().to_string()));
        }
        if let Some(cat) = category.filter(|s| !s.trim().is_empty()) {
            params.push(("category", cat.trim().to_string()));
        }
        if let Some(c) = country.filter(|s| !s.trim().is_empty()) {
            params.push(("country", c.trim().to_string()));
        }
        if let Some(q) = search.filter(|s| !s.trim().is_empty()) {
            params.push(("search", q.trim().to_string()));
        }
        if online_only {
            params.push(("online_only", "true".to_string()));
        } else if hide_offline {
            params.push(("hide_offline", "true".to_string()));
        }
        req = req.query(&params);
        let resp = req.send().await?;
        Self::parse_response(resp).await
    }

    pub async fn check_iptv_status(
        &self,
        library_id: Option<&str>,
        country: Option<&str>,
        category: Option<&str>,
        search: Option<&str>,
        limit: i64,
    ) -> Result<IptvHealthCheckResponse, ClientError> {
        let body = serde_json::json!({
            "library_id": library_id.filter(|s| !s.trim().is_empty()),
            "country": country.filter(|s| !s.trim().is_empty()),
            "category": category.filter(|s| !s.trim().is_empty()),
            "search": search.filter(|s| !s.trim().is_empty()),
            "limit": limit,
        });
        let resp = self
            .apply_auth(self.http.post(self.url("/Iptv/CheckStatus")))
            .json(&body)
            .send()
            .await?;
        Self::parse_response(resp).await
    }

    pub async fn report_iptv_status(
        &self,
        channel_id: &str,
        online: bool,
    ) -> Result<(), ClientError> {
        let body = serde_json::json!({
            "status": if online { "online" } else { "offline" },
        });
        let resp = self
            .apply_auth(
                self.http
                    .post(self.url(&format!("/Iptv/Channels/{channel_id}/Status"))),
            )
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(ClientError::Api {
                status,
                message: status.to_string(),
            })
        }
    }

    pub fn iptv_proxy_stream_url(&self, channel_id: &str) -> String {
        match self.token.as_deref() {
            Some(tok) if !tok.is_empty() => format!(
                "{}/Iptv/Channels/{channel_id}/stream.m3u8?api_key={tok}",
                self.base_url
            ),
            _ => format!("{}/Iptv/Channels/{channel_id}/stream.m3u8", self.base_url),
        }
    }

    pub async fn get_playback_info(&self, item_id: &str) -> Result<PlaybackInfoDto, ClientError> {
        let item = self.get_item(item_id).await?;
        let token = self.token.as_deref();
        let direct_stream_url = StreamUrls::direct_stream(&self.base_url, &item.id, token);
        let hls_playlist_url = StreamUrls::hls_master(&self.base_url, &item.id, token);
        let subtitle_urls = item
            .subtitles
            .iter()
            .map(|sub| SubtitleUrlDto {
                id: sub.id.clone(),
                language: sub.language.clone(),
                title: sub.title.clone(),
                url: StreamUrls::subtitle_vtt(&self.base_url, &item.id, &sub.id, token),
            })
            .collect();

        let transcoding_enabled = self
            .public_info()
            .await
            .map(|info| info.transcoding_enabled)
            .unwrap_or(false);

        let recommended_mode = if !transcoding_enabled {
            StreamMode::Direct
        } else {
            match item.container.to_lowercase().as_str() {
                "mp4" | "m4v" | "webm" | "mp3" | "m4a" | "ogg" | "flac" => StreamMode::Direct,
                _ => StreamMode::Hls,
            }
        };

        Ok(PlaybackInfoDto {
            item,
            direct_stream_url,
            hls_playlist_url,
            subtitle_urls,
            recommended_mode,
        })
    }
}
