# Code Signing Windows Slint dengan SignPath.io

Workflow [`.github/workflows/windows-slint-signpath.yml`](../.github/workflows/windows-slint-signpath.yml) (dan [`.github/workflows/release-clients.yml`](../.github/workflows/release-clients.yml)) sudah terhubung langsung ke **`signpath/github-action-submit-signing-request@v3`**.

---

## 1. Pengaturan di Portal SignPath.io

1. **Trusted Build System**:
   - Di SignPath **Organization → Trusted Build Systems**, tambahkan **GitHub.com**.
   - Pasang **SignPath GitHub App** di akun GitHub Anda dan berikan akses ke repository `diktus/jellyrust`.
2. **Project & Signing Policy**:
   - Buat/buka Project (misalnya slug: `jellyrust`) dan hubungkan dengan Trusted Build System `GitHub.com` (`diktus/jellyrust`).
   - Pastikan **Signing Policy** (misalnya slug: `test-signing`) sudah terhubung ke **Self-Signed Certificate** yang telah Anda buat di SignPath.io.
   - Tambahkan **CI User** sebagai **Submitter** pada Signing Policy tersebut, lalu salin **API Token**-nya.
3. **Artifact Configuration**:
   - Anda bisa memakai Artifact Configuration default untuk ZIP/PE, **atau** membuat konfigurasi baru menggunakan isi [`deploy/signpath/artifact-configuration.xml`](../deploy/signpath/artifact-configuration.xml) (`<zip-file><pe-file path="JellyRust-Windows-Slint-x86_64.exe" /></zip-file>`).

---

## 2. Tambahkan Secrets & Variables di GitHub Repository

Buka **https://github.com/diktus/jellyrust/settings/secrets/actions**:

### Tab **Secrets** (wajib):
| Nama | Nilai |
|---|---|
| `SIGNPATH_API_TOKEN` | API Token CI User dari SignPath.io |

### Tab **Variables** (wajib / opsional):
| Nama | Contoh Nilai | Keterangan |
|---|---|---|
| `SIGNPATH_ORGANIZATION_ID` | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` | Organization ID (UUID) dari SignPath Settings (boleh juga ditaruh di Secrets) |
| `SIGNPATH_PROJECT_SLUG` | `jellyrust` | Slug project di SignPath (default: `jellyrust`) |
| `SIGNPATH_SIGNING_POLICY_SLUG` | `test-signing` | Slug signing policy yang memakai self-signed cert Anda (default: `test-signing`) |
| `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG` | *(opsional)* | Kosongkan jika memakai default Artifact Configuration di SignPath |

---

## 3. Jalankan Signing & Upload ke Release

1. Buka tab **Actions** di `https://github.com/diktus/jellyrust/actions/workflows/windows-slint-signpath.yml`.
2. Klik **Run workflow** (pilih `release_tag: v0.1.0` dan opsional isi `signing_policy_slug`).
3. Workflow akan:
   - Mengompilasi `JellyRust-Windows-Slint-x86_64.exe` di `windows-latest` (mode GUI Windows murni tanpa konsol hitam),
   - Mengirim artifact ke SignPath.io (`signpath/github-action-submit-signing-request@v3`),
   - Memverifikasi `Get-AuthenticodeSignature` bahwa sertifikat sudah tertanam,
   - Mengunggah `JellyRust-Windows-Slint-x86_64.exe` bertanda tangan + `.sha256` langsung ke **GitHub Release `v0.1.0`**.

> **Catatan Self-Signed Certificate di Windows**:
> Karena memakai *self-signed certificate*, agar Windows menampilkan tanda tangan sebagai *Trusted* di PC Anda, unduh file sertifikat publik `.cer` dari SignPath.io lalu install ke **Local Machine → Trusted Root Certification Authorities** (dan **Trusted Publishers**) di Windows.
