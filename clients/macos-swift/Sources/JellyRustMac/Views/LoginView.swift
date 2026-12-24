import SwiftUI

struct LoginView: View {
    @Environment(AppState.self) private var state
    @State private var serverURL: String = "http://127.0.0.1:8096"
    @State private var username: String = ""
    @State private var password: String = ""

    var body: some View {
        VStack(spacing: 18) {
            VStack(spacing: 4) {
                Text("JellyRust macOS")
                    .font(.system(size: 26, weight: .bold))
                Text("Native SwiftUI · AVKit Hardware-Accelerated Player")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            VStack(alignment: .leading, spacing: 12) {
                TextField("URL Server (http://127.0.0.1:8096)", text: $serverURL)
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
                Button("Masuk") {
                    Task { await state.authenticate(url: serverURL, username: username, password: password, register: false) }
                }
                .buttonStyle(.borderedProminent)
                .tint(Color(red: 0.90, green: 0.60, blue: 0.24))
                .disabled(state.isLoading)

                Button("Daftar Akun Baru") {
                    Task { await state.authenticate(url: serverURL, username: username, password: password, register: true) }
                }
                .buttonStyle(.bordered)
                .disabled(state.isLoading)
            }
        }
        .padding(32)
        .frame(width: 420)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 16))
        .padding(40)
    }
}
