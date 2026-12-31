import XCTest

/// Talks to a real copy of Beam that ios/test.sh runs on the Mac: found through Bonjour,
/// a photo from the computer to the phone, and a link back.
final class TransferTests: XCTestCase {
    private let app = XCUIApplication()

    private func shot(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["SHOTS"] else { return }
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent(name + ".png"))
    }

    /// Tells the Mac's half of the test that this half is ready.
    private func say(_ word: String) {
        guard let folder = ProcessInfo.processInfo.environment["SHOTS"] else { return }
        FileManager.default.createFile(atPath: folder + "/" + word, contents: nil)
    }

    override func record(_ issue: XCTIssue) {
        shot("failure")
        super.record(issue)
    }

    func testBothWays() {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(\(ProcessInfo.processInfo.environment["LANGUAGE"] ?? "en"))"]
        app.launch()

        let computer = app.buttons["device-Studio PC"]
        XCTAssert(computer.waitForExistence(timeout: 30), "the phone does not see the computer")
        XCTAssert(app.buttons["device-MacBook Pro"].waitForExistence(timeout: 15))
        sleep(1)
        shot("1-nearby")
        app.buttons["settings"].tap()
        XCTAssert(app.buttons["done"].waitForExistence(timeout: 15), "Settings did not open")
        sleep(1)
        shot("2-settings")
        app.buttons["done"].tap()
        XCTAssert(app.buttons["done"].waitForNonExistence(timeout: 15), "Settings did not close")

        say("send-me-a-photo")
        let accept = app.buttons["accept"]
        XCTAssert(accept.waitForExistence(timeout: 30), "no request arrived")
        XCTAssertEqual(app.staticTexts["code"].label.filter(\.isNumber).count, 6)
        sleep(1)
        shot("3-request")
        accept.tap()
        let done = app.descendants(matching: .any)["transfer-completed"]
        XCTAssert(done.waitForExistence(timeout: 30), "the photo did not arrive")
        // The first photo ever saved asks for permission, some seconds later and over whatever is open.
        let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.buttons["Allow"]
        if allow.waitForExistence(timeout: 10) { allow.tap() }
        sleep(1)
        shot("4-received")

        say("expect-a-link")
        app.buttons["link"].firstMatch.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssert(field.waitForExistence(timeout: 5))
        field.typeText("example.com/trip")
        app.alerts.buttons.element(boundBy: 1).tap()
        XCTAssert(computer.waitForExistence(timeout: 5))
        shot("5-choose")
        computer.tap()
        sleep(2)
        shot("6-asking")
        let end = Date().addingTimeInterval(30)
        let folder = ProcessInfo.processInfo.environment["SHOTS"] ?? ""
        while Date() < end, !FileManager.default.fileExists(atPath: folder + "/link-arrived") { usleep(300_000) }
        XCTAssert(FileManager.default.fileExists(atPath: folder + "/link-arrived"), "the link did not arrive")
        sleep(1)
        shot("8-sent")
        app.buttons["recent"].tap()
        XCTAssert(app.buttons["done"].waitForExistence(timeout: 15), "Recent did not open")
        sleep(1)
        shot("7-recent")
        app.buttons["done"].tap()
        XCTAssert(app.buttons["done"].waitForNonExistence(timeout: 15))

        // A request must not get lost because Settings is open.
        app.buttons["settings"].tap()
        XCTAssert(app.buttons["done"].waitForExistence(timeout: 15))
        say("send-over-settings")
        XCTAssert(accept.waitForExistence(timeout: 30), "a request did not show over Settings")
        sleep(1)
        shot("9-over-settings")
        app.buttons["decline"].tap()
        XCTAssert(accept.waitForNonExistence(timeout: 15), "the request stayed after an answer")
        XCTAssert(app.buttons["done"].exists, "Settings closed by itself")
    }
}
