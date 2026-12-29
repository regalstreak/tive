import AVFoundation
import SwiftUI

/// How the computer writes down what is said.
struct Speech: Equatable {
    var model: String?, news: String?, tidy = false, words: [String] = [], models: [SpeechModel] = []

    init(_ json: J) { (model, news, tidy, words, models) = (json["model"].text, json["news"].text, json["tidy"].flag, json["words"].list.map(\.str), json["models"].list.map(SpeechModel.init)) }
}

struct SpeechModel: Identifiable, Equatable {
    let id: String, name: String, detail: String, place: String
    /// `ready`, or what it lacks: `key`, `absent`, `loading`.
    let state: String
    let recommended: Bool, size: Int, done: Int

    init(_ json: J) {
        (id, name, detail, place, state) = (json["id"].str, json["name"].str, json["detail"].str, json["place"].str, json["state"].str)
        (recommended, size, done) = (json["recommended"].flag, json["size"].int, json["done"].int)
    }
}

/// How often the loudness is noted, for the wave.
private let beat = 0.05
/// Someone who forgot about it should not fill the phone.
private let longest = 600.0
/// How often it is asked what comes next in talking, as in `tive_core::talk`.
private let talkBeat = 0.2
private let talk = "talk"

/// Dictation: while someone speaks, a wave takes the place of the message box, and then what they said is in it.
/// The computer writes it down, so that every app does it equally well.
@Observable final class Voice {
    enum Stage { case listening, writing, failed }

    private(set) var stage: Stage?
    /// From 0 to 1, one for each beat, the latest last.
    private(set) var levels: [Float] = []
    private(set) var since = Date.now
    /// When the last of them came, and when it began to be written down.
    @ObservationIgnored private(set) var last = Date.now
    /// Goes off without being looked at.
    private(set) var sends = false
    private(set) var problem = ""
    /// The microphone was pressed before it was known what listens.
    @ObservationIgnored var isWanted = false
    /// The user wants to talk back and forth, and the microphone is not on yet.
    var wantsTalk = false
    /// What goes on while they do: it listens, the agent works, or the answer is read out.
    private(set) var talks: String?
    @ObservationIgnored private var talking: Timer?
    @ObservationIgnored private var talkChat: String?

    @ObservationIgnored private unowned let store: Store
    @ObservationIgnored private var id = ""
    @ObservationIgnored private var sid: String?
    @ObservationIgnored private var recorder: AVAudioRecorder?
    @ObservationIgnored private var beats: Timer?
    @ObservationIgnored private let file = FileManager.default.temporaryDirectory.appending(path: "voice.m4a")

    init(_ store: Store) { self.store = store }

    /// For looking at it in a simulator, which would ask for the microphone of the Mac: a recording put there by hand.
    private var played: URL? {
        #if targetEnvironment(simulator)
        return URL.documentsDirectory.appending(path: "mic.m4a")
        #else
        return nil
        #endif
    }

    func start(_ nav: Navigator) {
        guard stage == nil, talks == nil else { return }
        // It takes something that can listen.
        if !store.connected || store.speech.map({ (store.prefs.ownModel ?? $0.model) == nil }) == true { wantsTalk = false }
        if !store.connected { store.toast = "Your computer writes down what you say, and cannot be reached"; return }
        // It says so in a moment, and then this goes on.
        guard let speech = store.speech else { isWanted = true; store.request("speech"); return }
        if (store.prefs.ownModel ?? speech.model) == nil { nav.sheet = .dictation; return }
        putKeyboardAway()
        if let news = speech.news, store.prefs.ownModel == nil {
            store.toast = news
            store.request("speech_set", ["told": speech.model])
        }
        if played != nil { return listen() }
        AVAudioApplication.requestRecordPermission { given in
            DispatchQueue.main.async { [self] in
                if given { listen() } else { wantsTalk = false; store.toast = "Allow the microphone for Tive in your phone's settings" }
            }
        }
    }

    private func listen() {
        if played == nil {
            // What the models are made for. More would only take longer to send.
            let form: [String: Any] = [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 16_000, AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 32_000]
            let session = AVAudioSession.sharedInstance()
            do {
                try session.setCategory(.record, mode: .default, options: .allowBluetoothHFP)
                try session.setActive(true)
                let recorder = try AVAudioRecorder(url: file, settings: form)
                recorder.isMeteringEnabled = true
                guard recorder.record() else { throw CocoaError(.fileWriteUnknown) }
                self.recorder = recorder
            } catch {
                letGo()
                store.toast = "The microphone is in use, or cannot be reached"
                return
            }
        }
        (id, sid, sends, since, last, levels, stage) = (UUID().uuidString, store.open, false, .now, .now, [], .listening)
        UIApplication.shared.isIdleTimerDisabled = true
        store.feel(.step)
        store.request("speech_warm")
        if wantsTalk { talkOn() }
        beats = Timer.scheduledTimer(withTimeInterval: beat, repeats: true) { [weak self] _ in self?.hear() }
    }

    /// Sends what was said once it is quiet, reads the answer out, and listens again.
    private func talkOn() {
        (wantsTalk, talkChat) = (false, store.open)
        talks = Core.call("talk", ["step": "start"])["doing"].str
        talking?.invalidate()
        talking = Timer.scheduledTimer(withTimeInterval: talkBeat, repeats: true) { [weak self] _ in self?.talkNext() }
    }

    private func talkNext() {
        // A new chat gets its name with what is said first.
        talkChat = talkChat ?? store.open
        if talkChat != store.open { return cancel() }
        // It says why, and can be tried again.
        if stage == .failed { return endTalk() }
        let level = stage == .listening ? levels.suffix(Int(talkBeat / beat)).max() ?? 0 : nil
        let next = Core.call("talk", ["step": "next", "level": level, "writes": stage == .writing, "speaks": store.aloud.reads == talk])
        let doing = next["doing"].str
        if talks != doing { talks = doing }
        switch next["next"].str {
        case "listen": listen()
        case "send": finish(true)
        case "say": store.aloud.say(next["text"].str, of: talk)
        case "end":
            cancel()
            if let why = next["text"].text { store.toast = why }
        default: break
        }
    }

    /// The user wants to say something now, rather than hear the rest.
    func talkNow() {
        store.aloud.stop()
        talks = Core.call("talk", ["step": "now"])["doing"].str
        listen()
    }

    private func endTalk() {
        wantsTalk = false
        guard talks != nil else { return }
        talks = nil
        _ = Core.call("talk", ["step": "end"])
        if store.aloud.reads == talk { store.aloud.stop() }
        talking?.invalidate()
        talking = nil
    }

    /// Nobody is listened to out of sight.
    func leave() {
        finish(false)
        endTalk()
        store.aloud.stop()
    }

    private func hear() {
        if let recorder {
            recorder.updateMeters()
            // A whisper can still be seen.
            levels.append(min(max((recorder.peakPower(forChannel: 0) + 48) / 42, 0), 1))
        } else {
            // Quiet when the recording is over, as whoever talks is.
            levels.append(levels.count % 14 < 2 || Date.now.timeIntervalSince(since) > 3 ? 0 : .random(in: 0.2...0.95))
        }
        last = .now
        if Date.now.timeIntervalSince(since) > longest { finish(false) }
    }

    private func letGo() {
        beats?.invalidate()
        beats = nil
        UIApplication.shared.isIdleTimerDisabled = false
        guard let recorder else { return }
        recorder.stop()
        self.recorder = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    func finish(_ sends: Bool) {
        // It is known by then whether it is to be sent.
        if stage == .writing { self.sends = self.sends || sends }
        guard stage == .listening else { return }
        letGo()
        // What goes into the message box is for the hands.
        if sends && talks != nil { _ = Core.call("talk", ["step": "sent"]) } else { endTalk() }
        self.sends = sends
        store.feel(.step)
        writeDown()
    }

    func writeDown() {
        (stage, last) = (.writing, .now)
        guard let data = try? Data(contentsOf: played ?? file) else { return cancel() }
        store.request("transcribe", ["id": id, "sid": sid, "mime": "audio/m4a", "data": data.base64EncodedString(), "model": store.prefs.ownModel])
    }

    func cancel() {
        endTalk()
        clear()
    }

    private func clear() {
        letGo()
        (id, stage) = ("", nil)
        try? FileManager.default.removeItem(at: file)
    }

    /// What was said, or why it is not known.
    func written(_ id: String, _ text: String?, _ why: String?) {
        guard id == self.id, stage == .writing else { return }
        guard let text else {
            (stage, problem) = (.failed, why ?? "It could not be written down")
            return store.feel(.no)
        }
        let goes = sends && sid == store.open, elsewhere = sid == store.open ? nil : sid
        clear()
        if let elsewhere {
            // Another chat has the message box now.
            store.prefs.keepDraft(elsewhere, joined(store.prefs.draft(elsewhere), text))
            store.toast = "What you said waits in its chat"
            return
        }
        store.draft.put(joined(store.draft.text, text))
        if goes { store.sendDraft() }
    }

    /// What was asked of the computer is lost with the connection. What was said is not.
    func interrupted() {
        if stage == .writing { (stage, problem) = (.failed, "Your computer went away. What you said is still here") }
    }
}

/// What was there, and what was said after it.
private func joined(_ before: String, _ said: String) -> String {
    let before = before.replacing(/\s+$/, with: "")
    return before.isEmpty ? said : before + " " + said
}

/// In the place of the message box while someone speaks, and until it is written down.
struct VoiceBar: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let voice = store.voice
        HStack(spacing: 8) {
            RoundButton("close", "Throw it away", size: 42, glyph: 18, onTap: voice.cancel)
            switch voice.stage {
            case .listening:
                Wave(voice: voice)
                TimelineView(.periodic(from: voice.since, by: 1)) { time in
                    let seconds = max(Int(time.date.timeIntervalSince(voice.since)), 0)
                    Text(verbatim: "\(seconds / 60):\(String(format: "%02d", seconds % 60))").type(14, .muted).monospacedDigit().frame(minWidth: 32)
                }
                RoundedRectangle(cornerRadius: 3).fill(Color.ink).frame(width: 13, height: 13).frame(width: 40, height: 40).lit(.quiet, 20)
                    .tap("Stop, and put it in the message", shrink: 0.9) { voice.finish(false) }
                Icon("send", 20, .white).frame(width: 40, height: 40).bead().tap("Send it as it is", shrink: 0.9) { voice.finish(true) }
            case .writing:
                Wave(voice: voice)
                Text(voice.sends ? "Sending…" : "Writing…").type(14, .muted).padding(.trailing, 12)
            case .failed:
                Text(voice.problem).type(14).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                RoundButton("settings", "Dictation settings", size: 40, glyph: 18) { nav.sheet = .dictation }
                Pill("Try again", height: 38, onTap: voice.writeDown)
            // The agent has the word.
            case nil:
                Working()
                Text(voice.talks ?? "").type(14, .muted).frame(maxWidth: .infinity, alignment: .leading)
                RoundButton("mic", "Say something now", size: 40, glyph: 19, onTap: voice.talkNow)
            }
        }.padding(.horizontal, 7).frame(height: 56)
    }
}

/// Bars that move to the left as time goes by, the latest at the right. While it is written down, a light runs through them.
private struct Wave: View {
    let voice: Voice

    var body: some View {
        let isWriting = voice.stage == .writing, levels = voice.levels
        TimelineView(.animation) { time in
            let gone = time.date.timeIntervalSince(voice.last), along = isWriting ? 0 : min(max(gone / beat, 0), 1)
            Canvas { canvas, size in
                let bar = 3.0, step = 5.5
                for ix in 0... {
                    let left = size.width - bar - (Double(ix) + along) * step
                    if left < 0 { break }
                    let level = ix < levels.count ? Double(levels[levels.count - 1 - ix]) : 0
                    let high = bar + (size.height - bar) * (ix == 0 && !isWriting ? level * max(along, 0.35) : level)
                    let place = left / size.width
                    var light = level == 0 ? 0.3 : 0.92
                    if isWriting {
                        let at = (gone * 0.7).truncatingRemainder(dividingBy: 1) * 1.6 - 0.3
                        light = 0.28 + 0.62 * max(1 - pow((place - at) / 0.22, 2), 0)
                    }
                    // Fades out where it leaves.
                    let shape = Path(roundedRect: CGRect(x: left, y: (size.height - high) / 2, width: bar, height: high), cornerRadius: bar / 2)
                    canvas.fill(shape, with: .color(.ink.opacity(light * min(place * 5, 1))))
                }
            }
        }.frame(height: 28).frame(maxWidth: .infinity).accessibilityElement().accessibilityLabel(isWriting ? "Being written down" : "Listening")
    }
}

private func weight(_ bytes: Int) -> String { bytes < 1_000_000_000 ? "\(bytes / 1_000_000) MB" : String(format: "%.1f GB", Double(bytes) / 1e9) }

/// What listens, chosen once for this computer and every device that is connected to it.
struct DictationSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.openURL) private var openURL
    @State private var key: String?
    @State private var words = ""

    var body: some View {
        let speech = store.speech, used = store.prefs.ownModel ?? speech?.model
        VStack(alignment: .leading, spacing: 0) {
            Text("Dictation").type(20, .ink, .semibold).padding(.horizontal, 14).accessibilityAddTraits(.isHeader)
            Text("What turns your words into text, in any language. Your computer does it, so this counts for all your devices.")
                .type(14, .muted).padding(EdgeInsets(top: 5, leading: 14, bottom: 10, trailing: 14))
            if let speech {
                ForEach(speech.models) { model in
                    row(model, chosen: used == model.id)
                    if model.id == "gemini" && key != nil { typing }
                }
                if let used { Toggle(isOn: Binding { store.prefs.ownModel != nil } set: { store.prefs.ownModel = $0 ? used : nil }) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Only for this phone").type(16)
                        Text("Your other devices keep the one they have").type(13.5, .muted)
                    }
                }.tint(.accent).padding(.horizontal, 14).padding(.vertical, 10) }
                if used == "gemini" {
                    Toggle(isOn: Binding { speech.tidy } set: { store.request("speech_set", ["tidy": $0]) }) {
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Tidy up what I say").type(16)
                            Text("Leaves out “um” and what you take back. But it also follows what sounds like an order to it, such as “make that shorter”").type(13.5, .muted)
                        }
                    }.tint(.accent).padding(.horizontal, 14).padding(.vertical, 10)
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("Your own words").type(16)
                    Text("Names and terms that are to be spelled right, with commas between them. They go along with what you say").type(13.5, .muted)
                    Field(value: $words, hint: "Kubernetes, Zoë")
                    if words != speech.words.joined(separator: ", ") { Pill("Save", primary: true, height: 36) { store.request("speech_set", ["words": words]) } }
                }.padding(.horizontal, 14).padding(.vertical, 10).onChange(of: speech.words, initial: true) { words = speech.words.joined(separator: ", ") }
                if let goes = goes(used) { Text(goes).type(13, .faint).padding(.horizontal, 14).padding(.vertical, 10) }
            } else if store.connected { Working().padding(14) } else { Text("Your computer cannot be reached").type(15, .muted).padding(14) }
        }
        .padding(.horizontal, 8).frame(maxWidth: .infinity, alignment: .leading)
        .onChange(of: store.connected, initial: true) { if store.connected { store.request("speech") } }
    }

    private func goes(_ model: String?) -> String? {
        switch model {
        case nil: nil
        case "gemini": "What you say goes to Google, which Tive tells not to keep it. With a free key, Google may still use it to improve its products. Names of files in your project go along, so that they are spelled right."
        case "openrouter": "What you say goes to Google by way of OpenRouter, and is paid from your balance there. Names of files in your project go along, so that they are spelled right."
        default: "What you say stays between this phone and your computer."
        }
    }

    @ViewBuilder private func row(_ model: SpeechModel, chosen: Bool) -> some View {
        let line = HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 8) {
                    Text(model.name).type(16, .ink, chosen ? .medium : .regular).lineLimit(1)
                    if model.recommended {
                        Text("Recommended").type(12, .accent).padding(.horizontal, 7).padding(.vertical, 2).background(Color.accent.opacity(0.18), in: RoundedRectangle(cornerRadius: 6))
                    }
                }
                Text("\(model.place). \(model.detail)" + size(model)).type(13.5, .muted)
                if model.state == "loading" { ProgressView(value: Double(model.done), total: Double(max(model.size, 1))).tint(.accent).padding(.top, 5) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            switch model.state {
            case "key": Pill("Add key", height: 38) { key = "" }
            case "absent": Pill("Download", height: 38) { store.request("speech_download", ["model": model.id]) }
            case "loading": Pill("Cancel", height: 38) { store.request("speech_stop", ["model": model.id]) }
            default: if chosen { Icon("check", 20, .accent) }
            }
        }.padding(.horizontal, 14).padding(.vertical, 9).frame(minHeight: 60)
        if model.state == "ready" {
            line.press(14) { store.feel(.step); if store.prefs.ownModel != nil { store.prefs.ownModel = model.id } else { store.request("speech_set", ["model": model.id]) } }.accessibilityAddTraits(chosen ? .isSelected : [])
        } else { line }
    }

    private func size(_ model: SpeechModel) -> String {
        switch model.state {
        case "absent": ". " + weight(model.size)
        case "loading": ". \(weight(model.done)) of \(weight(model.size))"
        default: ""
        }
    }

    private var typing: some View {
        VStack(alignment: .leading, spacing: 10) {
            Field(value: Binding { key ?? "" } set: { key = $0 }, hint: "Your key for the Gemini API").textInputAutocapitalization(.never).autocorrectionDisabled()
            HStack(spacing: 8) {
                Pill("Get a free key", height: 40) { if let url = URL(string: "https://aistudio.google.com/apikey") { openURL(url) } }
                Pill("Save", primary: true, enabled: key?.isEmpty == false, height: 40) {
                    store.toast = "Asking Google whether the key works…"
                    store.request("speech_set", ["key": key, "model": "gemini"])
                    key = nil
                }
            }
            Text("It is kept on your computer, readable only by you.").type(13, .faint)
        }.padding(.horizontal, 14).padding(.vertical, 6)
    }
}
