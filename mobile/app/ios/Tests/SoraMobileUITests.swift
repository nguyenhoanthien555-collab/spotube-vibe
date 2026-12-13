import Vision
import XCTest

final class SoraMobileUITests: XCTestCase {
    private let track = "Bossa Antigua"

    @MainActor
    func testDownloadAndPlayOfflineAfterRelaunch() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "app.soravibe.mobile")
        app.launch()

        let library = try waitForText("Thư viện", where: { $0.midY < 0.13 })
        tap(library, in: app)
        let playlists = try waitForText("Playlists")
        try waitForText("Liked Songs")
        try waitForText("Albums")
        try waitForText("Artists")
        try waitForText("Nghe gần đây")
        tap(try waitForText("Nhạc trên máy"), in: app)
        tap(try waitForText("Nhập tệp nhạc"), in: app)
        let pickerTitle = try waitForText("Recents", timeout: 25, where: { $0.midY > 0.72 })
        attachScreenshot("Audio document picker")
        let closePicker = app.buttons.matching(NSPredicate(format: "label IN %@", ["Cancel", "Close"])).firstMatch
        if closePicker.isHittable {
            closePicker.tap()
        } else {
            // iOS 26 shows an icon at the trailing edge of the picker's title bar.
            point(in: app, x: 0.90, y: 1 - pickerTitle.bounds.midY).tap()
        }
        try waitForText("Nhập tệp nhạc")
        let back = point(in: app, x: 0.08, y: 0.105)
        back.tap()
        tap(playlists, in: app)
        try waitForText("Kết nối Sora PC để mở thư viện")
        attachScreenshot("Library with PC connection required")
        tap(try waitForText("Cài đặt nguồn nhạc"), in: app)
        try waitForText("Máy chủ Sora PC")
        back.tap()
        try waitForText("Playlists")
        back.tap()
        try waitForText("Liked Songs")
        tap(try waitForText("Home", where: { $0.midY < 0.13 }), in: app)

        let homeTrack = try waitForText(track, where: { $0.midY > 0.45 })
        attachScreenshot("Sora Home")
        tap(homeTrack, in: app)
        let playing = try waitForText(track, where: { $0.midY < 0.2 })
        try waitForPlayback(second: 2)
        attachScreenshot("Streaming Bossa Antigua")

        tap(playing, in: app)
        try waitForText("Now Playing")
        let download = try waitForText("Tải bài")
        tap(download, in: app)
        tap(try waitForText("Đã tải", where: { $0.midY < 0.13 }), in: app)
        try waitForText("Downloads & Offline")
        try waitForText(track, timeout: 60, where: { $0.midY > 0.65 })
        attachScreenshot("Downloaded without restarting")

        point(in: app, x: 0.91, y: 0.11).tap()
        try waitForText("Settings")
        let theme = try waitForText("Liquid Glass", where: { $0.midX > 0.33 })
        tap(theme, in: app)
        try waitForText("Liquid Glass", where: { $0.midX < 0.33 })
        attachScreenshot("Settings and Liquid Glass")

        let speed = try scrollToText(in: app, matches: { line in
            line.text.replacingOccurrences(of: " ", with: "").range(
                of: #"^1[,.]5[×xX]?$"#, options: .regularExpression
            ) != nil
        })
        tap(speed, in: app)
        let offline = try scrollToText(in: app, matches: { line in
            line.text.hasPrefix("Offline ")
        })
        tap(offline, in: app)
        try waitForText("Offline đang bật")
        attachScreenshot("Offline and playback settings")

        app.terminate()
        app.launch()
        try waitForText(track, where: { $0.midY > 0.45 })
        let unsaved = try waitForText("Monkeys Spinning", where: { $0.midY > 0.45 })
        tap(unsaved, in: app)
        try waitForText("Offline", where: { $0.midY < 0.3 })

        tap(try waitForText("Đã tải", where: { $0.midY < 0.13 }), in: app)
        try waitForText("Downloads & Offline")
        let downloaded = try waitForText(track, where: { $0.midY > 0.65 })
        tap(downloaded, in: app)
        try waitForPlayback(second: 4)
        attachScreenshot("Playing the saved track in Offline mode")

        tap(try waitForText("Thư viện", where: { $0.midY < 0.13 }), in: app)
        tap(try waitForText("Nghe gần đây", where: { $0.midY < 0.8 }), in: app)
        let recent = try waitForText(track, where: { $0.midY > 0.65 })
        tap(recent, in: app)
        try waitForPlayback(second: 2)
        attachScreenshot("Playing the recent track in Offline mode")

        tap(try waitForText(track, where: { $0.midY < 0.20 }), in: app)
        try waitForText("Now Playing")
        let clock = point(in: app, x: 0.80, y: 0.105)
        clock.tap()
        try waitForText("Hẹn giờ tắt nhạc")
        tap(try waitForText("15 phút"), in: app)
        try waitForText("Now Playing")
        clock.tap()
        try waitForText("Hủy hẹn giờ")
        attachScreenshot("Sleep countdown")
        tap(try waitForText("Hủy hẹn giờ"), in: app)
        try waitForText("Now Playing")

        let beforeHome = try playbackSeconds()
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5))
        RunLoop.current.run(until: Date().addingTimeInterval(18))
        app.activate()
        let afterHome = try playbackSeconds()
        XCTAssertGreaterThanOrEqual(afterHome - beforeHome, 13, "The track should keep playing on Home")
        attachScreenshot("Elapsed time advanced while Sora was in the background")

        tap(try waitForText("Search", where: { $0.midY < 0.13 }), in: app)
        let search = try waitForText("hoặc link YouTube", where: { $0.midY > 0.7 })
        tap(search, in: app)
        app.typeText(track + "\n")
        try waitForText("Thư viện", where: { $0.midY < 0.13 })
        let result = try waitForText(track, where: { $0.midY > 0.56 && $0.midY < 0.73 })
        tap(result, in: app)
        try waitForPlayback(second: 2)
        attachScreenshot("Playing a locally saved result from Search")

        tap(try waitForText("Thư viện", where: { $0.midY < 0.13 }), in: app)
        let stats = try scrollToText(in: app, matches: { $0.text.contains("Thống kê") })
        tap(stats, in: app)
        try waitForText("Mini Wrapped")
        try waitForText("Lượt phát")
        _ = try scrollToText(in: app, matches: { $0.text.contains(track) })
        attachScreenshot("Listening statistics include the downloaded track")
    }

    private struct Line {
        let text: String
        // Vision uses normalized coordinates with the origin at the bottom left.
        let bounds: CGRect
    }

    @MainActor
    private func lines() throws -> [Line] {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = false
        let screenshot = XCUIScreen.main.screenshot()
        try VNImageRequestHandler(data: screenshot.pngRepresentation).perform([request])
        return (request.results ?? []).compactMap { observation in
            observation.topCandidates(1).first.map {
                Line(text: $0.string, bounds: observation.boundingBox)
            }
        }
    }

    @MainActor
    @discardableResult
    private func waitForText(
        _ text: String, timeout: TimeInterval = 15, where position: (CGRect) -> Bool = { _ in true }
    ) throws -> Line {
        try waitForLine(text, timeout: timeout) { line in
            line.text.localizedCaseInsensitiveContains(text) && position(line.bounds)
        }
    }

    @MainActor
    private func waitForPlayback(second: Int) throws {
        try waitForLine("player elapsed time of at least \(second) seconds", timeout: 45) { line in
            Self.elapsedSeconds(in: line).map { $0 >= second } ?? false
        }
    }

    @MainActor
    private func playbackSeconds() throws -> Int {
        let line = try waitForLine("current transport time", timeout: 4) {
            Self.elapsedSeconds(in: $0) != nil
        }
        return try XCTUnwrap(Self.elapsedSeconds(in: line))
    }

    private static func elapsedSeconds(in line: Line) -> Int? {
        // The elapsed time is on the left of the player, away from duration and status-bar time.
        guard line.bounds.midX < 0.15, (0.12 ... 0.29).contains(line.bounds.midY) else { return nil }
        let parts = line.text.split(separator: ":").compactMap { Int($0) }
        return parts.count == 2 ? parts[0] * 60 + parts[1] : nil
    }

    @MainActor
    @discardableResult
    private func waitForLine(
        _ description: String, timeout: TimeInterval, matches: (Line) -> Bool
    ) throws -> Line {
        let deadline = Date().addingTimeInterval(timeout)
        var visible: [Line] = []
        repeat {
            visible = try lines()
            if let line = visible.first(where: matches) { return line }
            RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        } while Date() < deadline
        attachScreenshot("Missing \(description)")
        return try XCTUnwrap(nil as Line?, "Expected \(description). Visible: \(visible.map(\.text))")
    }

    @MainActor
    private func scrollToText(in app: XCUIApplication, matches: (Line) -> Bool) throws -> Line {
        for _ in 0..<5 {
            if let line = try lines().first(where: { $0.bounds.midY > 0.20 && matches($0) }) {
                return line
            }
            point(in: app, x: 0.76, y: 0.72).press(
                forDuration: 0.1,
                thenDragTo: point(in: app, x: 0.76, y: 0.43),
                withVelocity: .slow,
                thenHoldForDuration: 0.6
            )
            // Let Slint settle the viewport before reading a button's position.
            RunLoop.current.run(until: Date().addingTimeInterval(1))
        }
        return try waitForLine("settings control", timeout: 3, matches: matches)
    }

    @MainActor
    private func tap(_ line: Line, in app: XCUIApplication) {
        point(in: app, x: line.bounds.midX, y: 1 - line.bounds.midY).tap()
    }

    @MainActor
    private func point(in app: XCUIApplication, x: CGFloat, y: CGFloat) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y))
    }

    @MainActor
    private func attachScreenshot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
