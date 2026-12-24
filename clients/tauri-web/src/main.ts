import Hls from "hls.js";
import {
  tauriApi,
  type LibraryDto,
  type MediaItemDto,
  type PlaybackInfoDto,
  type SeriesDetailDto,
  type SeriesDto,
} from "./tauri-ipc";

const authView = document.getElementById("auth-view") as HTMLElement;
const mainView = document.getElementById("main-view") as HTMLElement;
const authForm = document.getElementById("auth-form") as HTMLFormElement;
const authError = document.getElementById("auth-error") as HTMLElement;
const btnRegister = document.getElementById("btn-register") as HTMLButtonElement;
const serverUrlInput = document.getElementById("server-url") as HTMLInputElement;
const usernameInput = document.getElementById("username") as HTMLInputElement;
const passwordInput = document.getElementById("password") as HTMLInputElement;

const serverBadge = document.getElementById("server-badge") as HTMLElement;
const userNameEl = document.getElementById("user-name") as HTMLElement;
const libraryNavList = document.getElementById("library-nav-list") as HTMLElement;
const viewTitle = document.getElementById("view-title") as HTMLElement;
const catalogHeading = document.getElementById("catalog-heading") as HTMLElement;
const statusBanner = document.getElementById("status-banner") as HTMLElement;
const searchInput = document.getElementById("search-input") as HTMLInputElement;
const btnScanActive = document.getElementById("btn-scan-active") as HTMLButtonElement;
const btnLogout = document.getElementById("btn-logout") as HTMLButtonElement;

const seasonBar = document.getElementById("season-bar") as HTMLElement;
const btnBackShows = document.getElementById("btn-back-shows") as HTMLButtonElement;
const seriesOverviewEl = document.getElementById("series-overview") as HTMLElement;
const seasonTabsEl = document.getElementById("season-tabs") as HTMLElement;

const resumeSection = document.getElementById("resume-section") as HTMLElement;
const resumeGrid = document.getElementById("resume-grid") as HTMLElement;
const itemsGrid = document.getElementById("items-grid") as HTMLElement;
const emptyState = document.getElementById("empty-state") as HTMLElement;

const addLibDialog = document.getElementById("add-library-dialog") as HTMLDialogElement;
const addLibForm = document.getElementById("add-library-form") as HTMLFormElement;
const btnOpenAddLib = document.getElementById("btn-open-add-lib") as HTMLButtonElement;
const btnCancelLib = document.getElementById("btn-cancel-lib") as HTMLButtonElement;

const playerDialog = document.getElementById("player-dialog") as HTMLDialogElement;
const playerTitle = document.getElementById("player-title") as HTMLElement;
const playerMeta = document.getElementById("player-meta") as HTMLElement;
const videoEl = document.getElementById("video-player") as HTMLVideoElement;
const streamModeSelect = document.getElementById("stream-mode-select") as HTMLSelectElement;
const subtitleSelect = document.getElementById("subtitle-select") as HTMLSelectElement;
const btnClosePlayer = document.getElementById("btn-close-player") as HTMLButtonElement;

let serverOrigin = "";
let accessToken = "";
let libraries: LibraryDto[] = [];
let viewMode: "catalog" | "shows" | "series-detail" = "catalog";
let activeLibraryId: string | null = null;
let activeSeriesDetail: SeriesDetailDto | null = null;
let activeSeasonNumber = 1;
let activePlayback: PlaybackInfoDto | null = null;
let activeHls: Hls | null = null;
let progressTimer: number | null = null;

// Light-dismiss fallback for WebViews without native <dialog closedby="any">
if (!("closedBy" in HTMLDialogElement.prototype)) {
  const outside = (e: PointerEvent, dialog: HTMLDialogElement) => {
    const r = dialog.getBoundingClientRect();
    return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
  };
  let pressedOutside = false;
  addLibDialog.addEventListener("pointerdown", (e) => {
    pressedOutside = outside(e, addLibDialog);
  });
  addLibDialog.addEventListener("pointerup", (e) => {
    if (pressedOutside && outside(e, addLibDialog)) addLibDialog.close();
  });
}

function buildAuthedImageUrl(relativeUrl: string | null): string | null {
  if (!relativeUrl) return null;
  const base = serverOrigin.replace(/\/+$/, "");
  const sep = relativeUrl.includes("?") ? "&" : "?";
  return `${base}${relativeUrl}${sep}api_key=${encodeURIComponent(accessToken)}`;
}

function formatDuration(secs: number | null): string {
  if (!secs || secs <= 0) return "—";
  const hrs = Math.floor(secs / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  const rem = Math.floor(secs % 60);
  return hrs > 0
    ? `${hrs}:${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`
    : `${mins}:${String(rem).padStart(2, "0")}`;
}

function showStatus(msg: string) {
  statusBanner.textContent = msg;
  statusBanner.hidden = false;
  window.setTimeout(() => {
    statusBanner.hidden = true;
  }, 4500);
}

async function handleAuth(mode: "login" | "register") {
  authError.hidden = true;
  const serverUrl = serverUrlInput.value.trim();
  const username = usernameInput.value.trim();
  const password = passwordInput.value;

  try {
    const res =
      mode === "register"
        ? await tauriApi.register(serverUrl, username, password)
        : await tauriApi.login(serverUrl, username, password);

    serverOrigin = serverUrl;
    accessToken = res.access_token;
    userNameEl.textContent = res.user.is_admin ? `${res.user.username} (Admin)` : res.user.username;
    serverBadge.textContent = serverUrl.replace(/^https?:\/\//, "");
    authView.hidden = true;
    mainView.hidden = false;
    await refreshAll();
  } catch (err) {
    authError.textContent = String(err);
    authError.hidden = false;
  }
}

authForm.addEventListener("submit", (e) => {
  e.preventDefault();
  void handleAuth("login");
});

btnRegister.addEventListener("click", () => {
  void handleAuth("register");
});

btnLogout.addEventListener("click", async () => {
  await tauriApi.logout();
  accessToken = "";
  mainView.hidden = true;
  authView.hidden = false;
});

async function refreshAll() {
  libraries = await tauriApi.listLibraries();
  renderLibraryNav();
  await renderActiveView();
}

function renderLibraryNav() {
  libraryNavList.innerHTML = "";
  for (const lib of libraries) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `nav-item${viewMode === "catalog" && activeLibraryId === lib.id ? " active" : ""}`;
    btn.innerHTML = `<span>${lib.name}</span><small>${lib.item_count}</small>`;
    btn.addEventListener("click", () => {
      viewMode = "catalog";
      activeLibraryId = lib.id;
      viewTitle.textContent = lib.name;
      btnScanActive.hidden = false;
      updateNavSelection();
      void renderActiveView();
    });
    libraryNavList.appendChild(btn);
  }
}

function updateNavSelection() {
  document
    .querySelector<HTMLButtonElement>('[data-nav="home"]')
    ?.classList.toggle("active", viewMode === "catalog" && activeLibraryId === null);
  document
    .querySelector<HTMLButtonElement>('[data-nav="shows"]')
    ?.classList.toggle("active", viewMode === "shows" || viewMode === "series-detail");
  renderLibraryNav();
}

document.querySelector('[data-nav="home"]')?.addEventListener("click", () => {
  viewMode = "catalog";
  activeLibraryId = null;
  viewTitle.textContent = "Media Anda";
  btnScanActive.hidden = true;
  updateNavSelection();
  void renderActiveView();
});

document.querySelector('[data-nav="shows"]')?.addEventListener("click", () => {
  viewMode = "shows";
  activeLibraryId = null;
  viewTitle.textContent = "TV Shows & Seasons";
  btnScanActive.hidden = true;
  updateNavSelection();
  void renderActiveView();
});

btnBackShows.addEventListener("click", () => {
  viewMode = "shows";
  viewTitle.textContent = "TV Shows & Seasons";
  updateNavSelection();
  void renderActiveView();
});

async function renderActiveView() {
  seasonBar.hidden = viewMode !== "series-detail";
  if (viewMode === "shows") {
    resumeSection.hidden = true;
    catalogHeading.textContent = "Daftar TV Shows";
    const search = searchInput.value.trim() || null;
    const res = await tauriApi.listShows(null, search);
    renderSeriesCards(itemsGrid, res.series);
    emptyState.hidden = res.series.length > 0;
    return;
  }

  if (viewMode === "series-detail" && activeSeriesDetail) {
    resumeSection.hidden = true;
    renderSeriesDetail(activeSeriesDetail);
    return;
  }

  // Default catalog view
  catalogHeading.textContent = "Katalog Media";
  const search = searchInput.value.trim() || null;
  if (!activeLibraryId && !search) {
    const resume = await tauriApi.getResumeItems();
    resumeSection.hidden = resume.items.length === 0;
    renderCards(resumeGrid, resume.items);
  } else {
    resumeSection.hidden = true;
  }

  const catalog = await tauriApi.listItems(activeLibraryId, search);
  renderCards(itemsGrid, catalog.items);
  emptyState.hidden = catalog.items.length > 0;
}

function renderSeriesCards(container: HTMLElement, seriesList: SeriesDto[]) {
  container.innerHTML = "";
  for (const show of seriesList) {
    const card = document.createElement("article");
    card.className = "media-card";

    const thumb = document.createElement("div");
    thumb.className = "media-thumb";
    const imgUrl = buildAuthedImageUrl(show.poster_url);
    if (imgUrl) {
      const img = document.createElement("img");
      img.src = imgUrl;
      img.alt = show.name;
      img.loading = "lazy";
      img.onerror = () => {
        thumb.innerHTML = `<span class="media-kind-badge">TV SERIES</span>`;
      };
      thumb.appendChild(img);
    } else {
      thumb.innerHTML = `<span class="media-kind-badge">TV SERIES</span>`;
    }

    const title = document.createElement("h3");
    title.textContent = show.name;

    const meta = document.createElement("p");
    meta.className = "card-meta";
    meta.textContent = `${show.season_count} Season · ${show.episode_count} Episode`;

    const footer = document.createElement("footer");
    const openBtn = document.createElement("button");
    openBtn.type = "button";
    openBtn.className = "btn btn-primary";
    openBtn.textContent = "Seasons";
    openBtn.addEventListener("click", async () => {
      activeSeriesDetail = await tauriApi.getShowDetail(show.id);
      activeSeasonNumber = activeSeriesDetail.seasons[0]?.season_number ?? 1;
      viewMode = "series-detail";
      viewTitle.textContent = activeSeriesDetail.series.name;
      updateNavSelection();
      await renderActiveView();
    });

    const thumbBtn = document.createElement("button");
    thumbBtn.type = "button";
    thumbBtn.className = "btn btn-secondary";
    thumbBtn.textContent = "Poster";
    thumbBtn.title = "Extract poster dari public source (TVMaze/TMDB)";
    thumbBtn.addEventListener("click", async () => {
      showStatus(`Mengekstrak poster "${show.name}" dari public source...`);
      const res = await tauriApi.refreshShowArtwork(show.id);
      showStatus(`Poster diperbarui (sumber: ${res.source}).`);
      await renderActiveView();
    });

    footer.append(openBtn, thumbBtn);
    card.append(thumb, title, meta, footer);
    container.appendChild(card);
  }
}

function renderSeriesDetail(detail: SeriesDetailDto) {
  seriesOverviewEl.textContent = detail.series.overview ?? `${detail.series.season_count} Season · ${detail.series.episode_count} Episode`;
  seasonTabsEl.innerHTML = "";

  for (const season of detail.seasons) {
    const tab = document.createElement("button");
    tab.type = "button";
    tab.className = `season-tab${season.season_number === activeSeasonNumber ? " active" : ""}`;
    tab.textContent = `${season.name} (${season.episode_count})`;
    tab.addEventListener("click", () => {
      activeSeasonNumber = season.season_number;
      renderSeriesDetail(detail);
    });
    seasonTabsEl.appendChild(tab);
  }

  const currentSeason =
    detail.seasons.find((s) => s.season_number === activeSeasonNumber) ?? detail.seasons[0];
  catalogHeading.textContent = currentSeason ? currentSeason.name : "Episode";
  const episodes = currentSeason?.episodes ?? [];
  renderCards(itemsGrid, episodes);
  emptyState.hidden = episodes.length > 0;
}

function renderCards(container: HTMLElement, items: MediaItemDto[]) {
  container.innerHTML = "";
  for (const item of items) {
    const card = document.createElement("article");
    card.className = "media-card";

    const resLabel = item.width && item.height ? `${item.width}x${item.height}` : item.container.toUpperCase();
    const epTag =
      item.season_number != null && item.episode_number != null
        ? `S${String(item.season_number).padStart(2, "0")}E${String(item.episode_number).padStart(2, "0")} · `
        : "";
    const codecLabel = [item.video_codec, item.audio_codec].filter(Boolean).join(" / ");
    const subCount = item.subtitles.length > 0 ? ` · ${item.subtitles.length} sub` : "";

    const thumb = document.createElement("div");
    thumb.className = "media-thumb";
    const imgUrl = buildAuthedImageUrl(item.poster_url);
    if (imgUrl) {
      const img = document.createElement("img");
      img.src = imgUrl;
      img.alt = item.title;
      img.loading = "lazy";
      img.onerror = () => {
        thumb.innerHTML = `<span class="media-kind-badge">${item.kind} · ${resLabel}</span>`;
      };
      thumb.appendChild(img);
    } else {
      thumb.innerHTML = `<span class="media-kind-badge">${item.kind} · ${resLabel}</span>`;
    }

    const title = document.createElement("h3");
    title.textContent = item.title;
    title.title = item.title;

    const meta = document.createElement("p");
    meta.className = "card-meta";
    meta.textContent = `${epTag}${formatDuration(item.duration_secs)}${codecLabel ? ` · ${codecLabel}` : ""}${subCount}`;

    card.append(thumb, title, meta);

    if (item.duration_secs && item.playback_position_secs > 0) {
      const pct = Math.min(100, Math.round((item.playback_position_secs / item.duration_secs) * 100));
      const progress = document.createElement("progress");
      progress.max = 100;
      progress.value = pct;
      card.appendChild(progress);
    }

    const footer = document.createElement("footer");
    const playBtn = document.createElement("button");
    playBtn.type = "button";
    playBtn.className = "btn btn-primary";
    playBtn.textContent = item.playback_position_secs > 5 ? "Lanjutkan" : "Putar";
    playBtn.addEventListener("click", () => void openPlayer(item.id));

    const thumbBtn = document.createElement("button");
    thumbBtn.type = "button";
    thumbBtn.className = "btn btn-secondary";
    thumbBtn.textContent = "Thumb";
    thumbBtn.title = "Extract thumbnail dari public source";
    thumbBtn.addEventListener("click", async () => {
      showStatus(`Mengekstrak thumbnail "${item.title}"...`);
      const res = await tauriApi.refreshItemArtwork(item.id);
      showStatus(`Thumbnail diperbarui (sumber: ${res.source}).`);
      await renderActiveView();
    });

    footer.append(playBtn, thumbBtn);
    card.appendChild(footer);

    container.appendChild(card);
  }
}

let searchDebounce: number | null = null;
searchInput.addEventListener("input", () => {
  if (searchDebounce) window.clearTimeout(searchDebounce);
  searchDebounce = window.setTimeout(() => void renderActiveView(), 220);
});

btnOpenAddLib.addEventListener("click", () => addLibDialog.showModal());
btnCancelLib.addEventListener("click", () => addLibDialog.close());

addLibForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const name = (document.getElementById("lib-name") as HTMLInputElement).value.trim();
  const path = (document.getElementById("lib-path") as HTMLInputElement).value.trim();
  const kind = (document.getElementById("lib-kind") as HTMLSelectElement).value;

  try {
    const lib = await tauriApi.createLibrary(name, path, kind);
    addLibDialog.close();
    addLibForm.reset();
    showStatus(`Library "${lib.name}" dibuat. Memindai media & thumbnail...`);
    const report = await tauriApi.scanLibrary(lib.id);
    showStatus(
      `Scan selesai: ${report.added_items} media, ${report.series_indexed} series, ${report.artwork_fetched} thumbnail.`
    );
    await refreshAll();
  } catch (err) {
    showStatus(`Gagal menambah library: ${String(err)}`);
  }
});

btnScanActive.addEventListener("click", async () => {
  if (!activeLibraryId) return;
  try {
    showStatus("Memindai folder library...");
    const report = await tauriApi.scanLibrary(activeLibraryId);
    showStatus(
      `Scan selesai: ${report.scanned_files} file, ${report.added_items} baru, ${report.series_indexed} series, ${report.artwork_fetched} thumbnail.`
    );
    await refreshAll();
  } catch (err) {
    showStatus(`Scan gagal: ${String(err)}`);
  }
});

function destroyHls() {
  if (activeHls) {
    activeHls.destroy();
    activeHls = null;
  }
}

function attachStream(info: PlaybackInfoDto, mode: "direct" | "hls", startAt: number) {
  destroyHls();
  videoEl.pause();
  videoEl.innerHTML = "";

  for (const sub of info.subtitle_urls) {
    const track = document.createElement("track");
    track.kind = "subtitles";
    track.label = sub.title;
    track.srclang = sub.language;
    track.src = sub.url;
    videoEl.appendChild(track);
  }

  if (mode === "hls") {
    if (videoEl.canPlayType("application/vnd.apple.mpegurl")) {
      videoEl.src = info.hls_playlist_url;
    } else if (Hls.isSupported()) {
      activeHls = new Hls();
      activeHls.loadSource(info.hls_playlist_url);
      activeHls.attachMedia(videoEl);
    } else {
      videoEl.src = info.direct_stream_url;
    }
  } else {
    videoEl.src = info.direct_stream_url;
  }

  videoEl.onloadedmetadata = () => {
    if (startAt > 1 && startAt < (videoEl.duration || Infinity)) {
      videoEl.currentTime = startAt;
    }
    void videoEl.play().catch(() => {});
  };
}

async function openPlayer(itemId: string) {
  try {
    const info = await tauriApi.getPlaybackInfo(itemId);
    activePlayback = info;

    playerTitle.textContent = info.item.title;
    playerMeta.textContent = [
      info.item.container.toUpperCase(),
      info.item.width && info.item.height ? `${info.item.width}x${info.item.height}` : null,
      info.item.video_codec,
      info.item.audio_codec,
    ]
      .filter(Boolean)
      .join(" · ");

    streamModeSelect.value = info.recommended_mode;

    subtitleSelect.innerHTML = `<option value="">Off</option>`;
    info.subtitle_urls.forEach((sub, idx) => {
      const opt = document.createElement("option");
      opt.value = String(idx);
      opt.textContent = `${sub.title} (${sub.language})`;
      subtitleSelect.appendChild(opt);
    });

    attachStream(info, info.recommended_mode, info.item.playback_position_secs);
    playerDialog.showModal();

    if (progressTimer) window.clearInterval(progressTimer);
    progressTimer = window.setInterval(() => {
      if (!activePlayback || videoEl.paused) return;
      void tauriApi.reportProgress(activePlayback.item.id, videoEl.currentTime, false);
    }, 5000);
  } catch (err) {
    showStatus(`Gagal memuat media: ${String(err)}`);
  }
}

streamModeSelect.addEventListener("change", () => {
  if (!activePlayback) return;
  const pos = videoEl.currentTime || activePlayback.item.playback_position_secs;
  attachStream(activePlayback, streamModeSelect.value as "direct" | "hls", pos);
});

subtitleSelect.addEventListener("change", () => {
  const selected = subtitleSelect.value;
  for (let i = 0; i < videoEl.textTracks.length; i++) {
    videoEl.textTracks[i].mode = selected !== "" && Number(selected) === i ? "showing" : "disabled";
  }
});

async function closePlayer() {
  if (progressTimer) {
    window.clearInterval(progressTimer);
    progressTimer = null;
  }
  if (activePlayback) {
    await tauriApi
      .reportProgress(activePlayback.item.id, videoEl.currentTime || 0, true)
      .catch(() => {});
  }
  destroyHls();
  videoEl.pause();
  videoEl.removeAttribute("src");
  videoEl.load();
  activePlayback = null;
  if (playerDialog.open) playerDialog.close();
  await renderActiveView();
}

btnClosePlayer.addEventListener("click", () => void closePlayer());
playerDialog.addEventListener("cancel", (e) => {
  e.preventDefault();
  void closePlayer();
});
