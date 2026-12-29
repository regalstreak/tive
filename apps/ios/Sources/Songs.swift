import AVFoundation
import SwiftUI

/// Plays the sounds that answers name, one at a time. It goes on while its message scrolls away, and ends with the chat.
@Observable final class Songs {
    /// The one that was played last, by message and path.
    private(set) var key: String?
    private(set) var plays = false
    private(set) var why: String?
    private(set) var now = 0.0
    private(set) var length = 0.0

    @ObservationIgnored private var player: AVPlayer?
    @ObservationIgnored private var watch: Task<Void, Never>?

    func toggle(_ wanted: String, _ path: String, _ store: Store) {
        guard let player, wanted == key, why == nil else { return start(wanted, path, store) }
        if plays { return hold() }
        if length > 0, now >= length - 0.05 { go(0) }
        player.play()
        plays = true
    }

    private func start(_ wanted: String, _ path: String, _ store: Store) {
        stop()
        (key, plays) = (wanted, true)
        watch = Task { @MainActor [weak self] in
            let address = await store.address(store.thing(path))
            guard let self, !Task.isCancelled else { return }
            guard let address else { return fail("Your computer cannot be reached") }
            try? AVAudioSession.sharedInstance().setCategory(.playback)
            let next = AVPlayer(url: address)
            player = next
            if plays { next.play() }
            // It says nothing by itself when it cannot.
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(200))
                if Task.isCancelled { return }
                if next.currentItem?.status == .failed { return fail(store.connected ? "It cannot be played here" : "Your computer cannot be reached") }
                let long = next.currentItem?.duration.seconds ?? 0, at = next.currentTime().seconds
                if long.isFinite, length != long { length = long }
                if at.isFinite, now != at { now = at }
                if plays, length > 0, now >= length - 0.05 { plays = false }
                // A call, or another app that plays.
                if plays, length > 0, next.timeControlStatus == .paused { plays = false }
            }
        }
    }

    private func fail(_ why: String) { (self.why, plays, player) = (why, false, nil) }

    func go(_ to: Double) {
        now = to
        player?.seek(to: CMTime(seconds: to, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    func hold() {
        player?.pause()
        plays = false
    }

    func stop() {
        watch?.cancel()
        player?.pause()
        (watch, player, key, why, plays, now, length) = (nil, nil, nil, nil, false, 0, 0)
    }
}

/// A sound in an answer: play it, see how far it is, and go elsewhere in it.
struct Song: View {
    @Environment(Store.self) private var store
    let of: String, path: String, about: String
    @State private var held: Double?

    var body: some View {
        let songs = store.songs, key = of + "/" + path, isIt = songs.key == key, plays = isIt && songs.plays
        let length = isIt ? songs.length : 0, now = held.map { $0 * length } ?? (isIt ? songs.now : 0)
        HStack(spacing: 6) {
            RoundButton(plays ? "pause" : "play", plays ? "Pause" : "Play", size: 44, color: .ink) { songs.toggle(key, path, store) }
            VStack(alignment: .leading, spacing: 0) {
                Text(about).type(15).lineLimit(1)
                if isIt, let why = songs.why { Text(why).type(12.5, .soft).lineLimit(1).frame(height: 26) } else {
                    HStack(spacing: 10) {
                        bar(length > 0 ? min(max(now / length, 0), 1) : 0, length, songs)
                        Text(length > 0 ? "\(clock(now)) / \(clock(length))" : clock(0)).type(12, .faint).monospacedDigit()
                    }.frame(height: 26)
                }
            }
        }.padding(.leading, 6).padding(.trailing, 14).padding(.vertical, 6).lit(.card, 16).frame(maxWidth: 440)
    }

    private func bar(_ share: Double, _ length: Double, _ songs: Songs) -> some View {
        GeometryReader { room in
            let wide = max(room.size.width, 1)
            ZStack(alignment: .leading) {
                Capsule().fill(Color.active).frame(height: 4)
                Capsule().fill(Color.accent).frame(width: wide * share, height: 4)
                if length > 0 { Circle().fill(Color.accent).frame(width: 12, height: 12).offset(x: wide * share - 6) }
            }.frame(maxHeight: .infinity).contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { held = min(max($0.location.x / wide, 0), 1) }.onEnded { _ in
                    if let held { songs.go(held * length) }
                    held = nil
                }, isEnabled: length > 0)
        }.accessibilityElement().accessibilityLabel("Position").accessibilityValue(clock(share * length))
            .accessibilityAdjustableAction { songs.go(min(max(share * length + ($0 == .increment ? 10 : -10), 0), length)) }
    }

    private func clock(_ seconds: Double) -> String {
        let all = Int(max(seconds, 0))
        return all >= 3600 ? String(format: "%d:%02d:%02d", all / 3600, all / 60 % 60, all % 60) : String(format: "%d:%02d", all / 60, all % 60)
    }
}
