import SwiftUI

@main
struct BeamApp: App {
    @Environment(\.scenePhase) private var phase

    init() {
        Engine.emptyWaiting()
        Engine.shared.start()
        Engine.shared.onSaved = { paths in Task { await Library.keep(paths) } }
        Background.register()
    }

    var body: some Scene {
        WindowGroup {
            HomeView()
                .environment(Engine.shared)
        }
        .onChange(of: phase, initial: true) { _, now in
            switch now {
            case .active: Engine.shared.resume()
            // A transfer that is on its way continues; see Background.
            case .background: Engine.shared.pause()
            default: break
            }
        }
    }
}
