// A sign-in screen in plain SwiftUI: a PIN field, a button and a line that
// answers; a line that answers a double tap; a name field echoed back, in
// whatever language it is typed. Nothing of Rehearse is inside: its outside
// driver reads it through XCUITest.

import SwiftUI

@main
struct PlainApp: App {
    var body: some Scene {
        WindowGroup { SignIn() }
    }
}

struct SignIn: View {
    @State private var pin = ""
    @State private var answer = ""
    @State private var wave = "Double-tap to wave"
    @State private var name = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SecureField("PIN", text: $pin)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("pin")
            Button("Sign in") { answer = pin == "1234" ? "Welcome back" : "Wrong PIN" }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("signIn")
            Text(answer).accessibilityIdentifier("answer")
            Text(wave)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
                .onTapGesture(count: 2) { wave = "Waved" }
                .accessibilityIdentifier("wave")
            TextField("Name", text: $name)
                .textFieldStyle(.roundedBorder)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .accessibilityIdentifier("name")
            Text(name.isEmpty ? "" : "Hello, \(name)").accessibilityIdentifier("greeting")
            Spacer()
        }
        .padding(24)
    }
}
