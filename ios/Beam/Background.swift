import BackgroundTasks
import UIKit

/// Lets a transfer finish after the person leaves the app. From iOS 26 the system shows it as
/// a Live Activity and gives it time; before that there are about thirty seconds.
@MainActor
enum Background {
    private static let id = (Bundle.main.bundleIdentifier ?? "") + ".transfer"
    private static var short = UIBackgroundTaskIdentifier.invalid
    private static var long: BGTask?
    private static var asked = false

    static func register() {
        if #available(iOS 26, *) {
            BGTaskScheduler.shared.register(forTaskWithIdentifier: id, using: .main) { task in
                MainActor.assumeIsolated {
                    guard let task = task as? BGContinuedProcessingTask else { return }
                    long = task
                    task.expirationHandler = {
                        DispatchQueue.main.async {
                            Engine.shared.transfers.filter(\.isRunning).forEach(Engine.shared.cancel)
                            end(done: false)
                        }
                    }
                    update()
                }
            }
        }
        watch()
    }

    private static func watch() {
        withObservationTracking { _ = Engine.shared.transfers } onChange: {
            DispatchQueue.main.async {
                update()
                watch()
            }
        }
    }

    private static func update() {
        guard let now = Engine.shared.transfers.first(where: { $0.status == "transferring" }) else {
            if !Engine.shared.transfers.contains(where: \.isRunning) { end(done: true) }
            return
        }
        if short == .invalid {
            short = UIApplication.shared.beginBackgroundTask { release() }
        }
        guard #available(iOS 26, *) else { return }
        let title = now.incoming ? String(localized: "Receiving from \(now.peerName)") : String(localized: "Sending to \(now.peerName)")
        if let task = long as? BGContinuedProcessingTask {
            task.progress.totalUnitCount = max(1, now.bytesTotal)
            task.progress.completedUnitCount = now.bytesDone
            task.updateTitle(title, subtitle: now.summary)
        } else if !asked, UIApplication.shared.applicationState == .active {
            asked = true
            let request = BGContinuedProcessingTaskRequest(identifier: id, title: title, subtitle: now.summary)
            request.strategy = .fail
            try? BGTaskScheduler.shared.submit(request)
        }
    }

    private static func end(done: Bool) {
        long?.setTaskCompleted(success: done)
        long = nil
        asked = false
        release()
    }

    private static func release() {
        guard short != .invalid else { return }
        UIApplication.shared.endBackgroundTask(short)
        short = .invalid
    }
}
