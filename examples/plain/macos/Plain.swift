// A sign-in window in plain SwiftUI for macOS: a PIN field, a button and a
// line that answers; a line that answers a double click; a name field echoed
// back, in whatever language it is typed; and a button that asks before it
// signs out. Nothing of Rehearse is inside: its outside driver reads it
// through the accessibility API, as VoiceOver does.

import SwiftUI

@main
struct PlainApp: App {
    init() {
        // Started as a plain executable, not by Finder: a window of its own in front, as an app's.
        NSApplication.shared.setActivationPolicy(.regular)
        DispatchQueue.main.async { NSApplication.shared.activate(ignoringOtherApps: true) }
    }

    var body: some Scene {
        WindowGroup("Plain") { SignIn().frame(minWidth: 360, minHeight: 420) }
    }
}

struct SignIn: View {
    @State private var pin = ""
    @State private var answer = ""
    @State private var wave = "Double-click to wave"
    @State private var name = ""
    @State private var asking = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            SecureField("PIN", text: $pin)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("pin")
            Button("Sign in") { answer = pin == "1234" ? "Welcome back" : "Wrong PIN" }
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("signIn")
            Text(answer).accessibilityIdentifier("answer")
            Text(wave)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
                .onTapGesture(count: 2) { wave = "Waved" }
                .accessibilityIdentifier("wave")
            TextField("Name", text: $name)
                .textFieldStyle(.roundedBorder)
                .autocorrectionDisabled()
                .accessibilityIdentifier("name")
            Text(name.isEmpty ? "" : "Hello, \(name)").accessibilityIdentifier("greeting")
            Button("Sign out") { asking = true }
                .accessibilityIdentifier("signOut")
                .alert("Sign out of Plain?", isPresented: $asking) {
                    Button("Sign me out", role: .destructive) { answer = "Signed out" }
                    Button("Cancel", role: .cancel) {}
                }
            Spacer()
        }
        .padding(24)
    }
}
