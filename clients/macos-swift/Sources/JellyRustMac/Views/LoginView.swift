import SwiftUI

struct LoginView: View {
    @Environment(AppState.self) private var state
    @State private var serverURL: String = ""
    @State private var username: String = ""
    @State private var password: String = ""

    var body: some View {
        ZStack {
            RadialGradient(
                colors: [CinemaColors.accentCyan.opacity(0.18), CinemaColors.canvas],
                center: .top,
                startRadius: 20,
                endRadius: 560
            )
            .ignoresSafeArea()

            VStack(spacing: 20) {
                HStack(spacing: 12) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 11)
                            .fill(
                                LinearGradient(
                                    colors: [CinemaColors.accentCyanBright, Color(red: 0, green: 0.47, blue: 0.71)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                )
                            )
                            .frame(width: 42, height: 42)
                        Image(systemName: "play.fill")
                            .font(.system(size: 18, weight: .black))
                            .foregroundStyle(CinemaColors.playWhiteInk)
                    }

                    VStack(alignment: .leading, spacing: 2) {
                        Text("JellyRust")
                            .font(.system(size: 24, weight: .heavy))
                            .foregroundStyle(CinemaColors.textPrimary)
                        Text("macOS Cinema Player · Direct Play & libmpv (MKV/MP4)")
                            .font(.caption)
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    Spacer()
                }

                VStack(alignment: .leading, spacing: 12) {
                    TextField("URL Server (http://192.168.101.21:8096)", text: $serverURL)
                        .textFieldStyle(.roundedBorder)
                    TextField("Username", text: $username)
                        .textFieldStyle(.roundedBorder)
                    SecureField("Password", text: $password)
                        .textFieldStyle(.roundedBorder)
                }

                if let err = state.errorMessage {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.red)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }

                HStack(spacing: 12) {
                    Button {
                        Task { await state.authenticate(url: serverURL, username: username, password: password, register: false) }
                    } label: {
                        Text(state.isLoading ? "Menghubungkan..." : "Masuk")
                            .font(.system(size: 14, weight: .bold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(CinemaColors.accentCyan)
                    .disabled(state.isLoading)

                    Button("Daftar") {
                        Task { await state.authenticate(url: serverURL, username: username, password: password, register: true) }
                    }
                    .buttonStyle(.bordered)
                    .disabled(state.isLoading)
                }
            }
            .padding(30)
            .frame(width: 430)
            .background(CinemaColors.surface, in: RoundedRectangle(cornerRadius: 18))
            .overlay(
                RoundedRectangle(cornerRadius: 18)
                    .strokeBorder(CinemaColors.border, lineWidth: 1)
            )
            .shadow(color: .black.opacity(0.6), radius: 28, y: 12)
        }
        .onAppear {
            if serverURL.isEmpty {
                serverURL = state.serverURL
            }
        }
    }
}
