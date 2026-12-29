import AVFoundation
import NaturalLanguage

/// Reads out with a voice of this phone, in the language of the text. What is read is not sent anywhere.
@Observable final class Aloud: NSObject, AVSpeechSynthesizerDelegate {
    /// The message being read, or `talk`.
    private(set) var reads: String?

    @ObservationIgnored private let voice = AVSpeechSynthesizer()
    /// The one that counts: an earlier one also says that it ended.
    @ObservationIgnored private var said: AVSpeechUtterance?

    override init() {
        super.init()
        voice.delegate = self
    }

    func say(_ text: String, of name: String) {
        stop()
        let said = AVSpeechUtterance(string: text)
        if let language = NLLanguageRecognizer.dominantLanguage(for: text), let fits = AVSpeechSynthesisVoice(language: language.rawValue),
           // The user's own voice for their language is better than any for it.
           !AVSpeechSynthesisVoice.currentLanguageCode().hasPrefix(language.rawValue) { said.voice = fits }
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .spokenAudio, options: .duckOthers)
        try? session.setActive(true)
        (self.said, reads) = (said, name)
        voice.speak(said)
    }

    func stop() {
        guard reads != nil else { return }
        (said, reads) = (nil, nil)
        voice.stopSpeaking(at: .immediate)
        rest()
    }

    private func rest() { try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation) }

    func speechSynthesizer(_: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        DispatchQueue.main.async { [self] in
            guard utterance === said else { return }
            (said, reads) = (nil, nil)
            rest()
        }
    }
}
