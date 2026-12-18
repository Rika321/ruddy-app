// Ruddy's dictation helper.
//
// Listens to the microphone and writes what it hears to stdout, one JSON object
// per line, until "stop" (finish and keep the words) or "cancel" arrives on
// stdin. The system's own speech models turn the audio into text on this Mac;
// nothing is sent anywhere.
//
//   ruddy-dictate                 listen to the microphone
//   ruddy-dictate --file <path>   transcribe an audio file instead (used by tests)
//   ruddy-dictate --locale <id>   pick the language, e.g. en-US or zh-CN+en-US
//
// Lines written:
//   {"type":"preparing","message":"…","progress":0.4}   getting the speech model ready
//   {"type":"listening","locale":"en-US"}               the microphone is on
//   {"type":"level","value":0.42}                       loudness, 0 to 1, about 15 a second
//   {"type":"text","final":"…","volatile":"…"}          words so far; `volatile` may still change
//   {"type":"done","text":"…","reason":"stop"}          finished; `reason` is "limit" after five minutes
//   {"type":"cancelled"}
//   {"type":"error","code":"…","message":"…"}

import AVFoundation
import Foundation
import Speech

/// Longest a recording may run before it is finished on its own.
let recordingLimit: Duration = .seconds(300)

final class Output: @unchecked Sendable {
    private let lock = NSLock()

    func send(_ fields: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: fields) else { return }
        lock.lock()
        defer { lock.unlock() }
        FileHandle.standardOutput.write(data + Data([0x0a]))
    }
}

let output = Output()

func fail(_ code: String, _ message: String) -> Never {
    output.send(["type": "error", "code": code, "message": message])
    exit(1)
}

/// Set once the microphone is on. Before that, "cancel" ends the helper straight away,
/// even in the middle of a model download.
final class Flag: @unchecked Sendable {
    private let lock = NSLock()
    private var value = false

    func set() {
        lock.lock()
        value = true
        lock.unlock()
    }

    var isSet: Bool {
        lock.lock()
        defer { lock.unlock() }
        return value
    }
}

let listening = Flag()

/// Lines from Ruddy. End of input means Ruddy went away, which cancels.
let commands: AsyncStream<String> = {
    let (stream, sink) = AsyncStream.makeStream(of: String.self)
    Thread.detachNewThread {
        while true {
            let command = readLine()?.trimmingCharacters(in: .whitespaces) ?? "cancel"
            if command == "cancel" && !listening.isSet {
                output.send(["type": "cancelled"])
                exit(0)
            }
            sink.yield(command)
            if command == "cancel" {
                break
            }
        }
        sink.finish()
    }
    return stream
}()

/// Waits for "stop" or "cancel". Returns "limit" if the recording runs too long first.
func nextCommand() async -> String {
    await withTaskGroup(of: String.self) { group in
        group.addTask {
            for await command in commands where command == "stop" || command == "cancel" {
                return command
            }
            return "cancel"
        }
        group.addTask {
            try? await Task.sleep(for: recordingLimit)
            return Task.isCancelled ? "cancel" : "limit"
        }
        let first = await group.next() ?? "cancel"
        group.cancelAll()
        return first
    }
}

/// Reports how loud the microphone is, a few times a second.
final class Meter: @unchecked Sendable {
    private var last = Date.distantPast

    func measure(_ buffer: AVAudioPCMBuffer) {
        guard let samples = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return }
        let count = Int(buffer.frameLength)
        var sum: Float = 0
        for index in 0..<count {
            sum += samples[index] * samples[index]
        }
        let decibels = 20 * log10(max(sqrt(sum / Float(count)), 1e-7))
        let level = min(max((decibels + 55) / 45, 0), 1)
        let now = Date()
        guard now.timeIntervalSince(last) >= 0.066 else { return }
        last = now
        output.send(["type": "level", "value": (Double(level) * 100).rounded() / 100])
    }
}

/// Converts one microphone buffer into the format the speech model wants.
func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter, to format: AVAudioFormat) -> AVAudioPCMBuffer? {
    let ratio = format.sampleRate / buffer.format.sampleRate
    let capacity = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up)) + 64
    guard let converted = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity) else { return nil }
    var given = false
    var error: NSError?
    let status = converter.convert(to: converted, error: &error) { _, state in
        if given {
            state.pointee = .noDataNow
            return nil
        }
        given = true
        state.pointee = .haveData
        return buffer
    }
    guard status != .error, converted.frameLength > 0 else { return nil }
    return converted
}

enum Source {
    case microphone
    /// A whole file at once.
    case file(String)
    /// A file played in real time through the same path as the microphone, for tests.
    case simulated(String)
}

/// A converter from the incoming audio to the speech model's format. Stereo is mixed down.
func makeConverter(from incoming: AVAudioFormat, to format: AVAudioFormat) -> AVAudioConverter {
    guard incoming.sampleRate > 0, incoming.channelCount > 0,
          let converter = AVAudioConverter(from: incoming, to: format)
    else {
        fail("format", "The audio could not be converted for the speech model.")
    }
    converter.primeMethod = .none
    converter.downmix = true
    return converter
}

@available(macOS 26, *)
enum Session {
    static func run(source: Source, localeID: String?) async {
        let bilingual = localeID == "zh-CN+en-US"
        let wanted = bilingual ? Locale(identifier: "en-US") : localeID.map { Locale(identifier: $0) } ?? Locale.current
        guard let locale = await DictationTranscriber.supportedLocale(equivalentTo: wanted) else {
            let language = Locale.current.localizedString(forIdentifier: wanted.identifier) ?? wanted.identifier
            fail("locale", "Dictation does not support \(language) on this Mac.")
        }
        let transcriber = DictationTranscriber(
            locale: locale,
            contentHints: [],
            transcriptionOptions: [.punctuation],
            reportingOptions: [.volatileResults, .frequentFinalization],
            attributeOptions: bilingual ? [.audioTimeRange, .transcriptionConfidence] : []
        )
        let mandarin: SpeechTranscriber?
        if bilingual {
            guard SpeechTranscriber.isAvailable,
                  let chinese = await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: "zh-CN")) else {
                fail("locale", "Bilingual dictation is unavailable on this Mac. Choose Mandarin or English beside the mic.")
            }
            mandarin = SpeechTranscriber(
                locale: chinese, transcriptionOptions: [], reportingOptions: [.volatileResults],
                attributeOptions: [.audioTimeRange, .transcriptionConfidence]
            )
        } else {
            mandarin = nil
        }
        var modules: [any LocaleDependentSpeechModule] = [transcriber]
        if let mandarin { modules.append(mandarin) }
        do {
            try await prepareModels(for: modules)
        } catch {
            fail("model", "Could not get the speech model ready: \(error.localizedDescription)")
        }

        let analyzer = SpeechAnalyzer(modules: modules)
        let language = bilingual ? "zh-CN+en-US" : locale.identifier(.bcp47)
        let collector = Task { () throws -> String in
            if let mandarin {
                return try await Bilingual.collect(mandarin: mandarin, english: transcriber)
            }
            var settled = ""
            for try await result in transcriber.results {
                let text = String(result.text.characters)
                if result.isFinal { settled += text }
                output.send(["type": "text", "final": settled, "volatile": result.isFinal ? "" : text])
            }
            return settled
        }

        let reason: String
        switch source {
        case .microphone:
            reason = await listen(with: analyzer, language: language)
        case .file(let path):
            await transcribe(file: path, with: analyzer)
            reason = "stop"
        case .simulated(let path):
            reason = await simulate(path: path, with: analyzer, language: language)
        }

        switch await collector.result {
        case .success(let text):
            if reason == "cancel" {
                output.send(["type": "cancelled"])
            } else {
                output.send(["type": "done", "text": text.trimmingCharacters(in: .whitespacesAndNewlines), "reason": reason])
            }
            exit(0)
        case .failure(let error):
            if reason == "cancel" {
                output.send(["type": "cancelled"])
                exit(0)
            }
            fail("transcribe", "Could not turn the speech into text: \(error.localizedDescription)")
        }
    }

    /// Use one download for all languages. The main actor serializes each check and write with cancellation.
    @MainActor
    static func prepareModels(for modules: [any LocaleDependentSpeechModule]) async throws {
        if let request = try await AssetInventory.assetInstallationRequest(supporting: modules) {
            let progress = request.progress
            let reporter = Task {
                var lastPercent = -1.0
                while !Task.isCancelled {
                    let percent = (progress.fractionCompleted * 100).rounded()
                    if percent > lastPercent {
                        lastPercent = percent
                        output.send([
                            "type": "preparing",
                            "message": "Downloading the speech model",
                            "progress": percent / 100,
                        ])
                    }
                    try? await Task.sleep(for: .milliseconds(500))
                }
            }
            defer { reporter.cancel() }
            try await request.downloadAndInstall()
        }
        let reserved = await AssetInventory.reservedLocales
        for locale in modules.flatMap(\.selectedLocales) {
            if reserved.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) { continue }
            _ = try? await AssetInventory.reserve(locale: locale)
        }
    }

    static func transcribe(file path: String, with analyzer: SpeechAnalyzer) async {
        do {
            let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
            if let end = try await analyzer.analyzeSequence(from: file) {
                try await analyzer.finalizeAndFinish(through: end)
            } else {
                await analyzer.cancelAndFinishNow()
            }
        } catch {
            fail("file", "Could not transcribe \(path): \(error.localizedDescription)")
        }
    }

    /// The model's audio format, with the model loaded and ready for it.
    static func ready(_ analyzer: SpeechAnalyzer) async -> AVAudioFormat {
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: analyzer.modules) else {
            fail("format", "The speech model did not offer an audio format.")
        }
        do {
            try await analyzer.prepareToAnalyze(in: format)
        } catch {
            fail("model", "Could not start the speech model: \(error.localizedDescription)")
        }
        return format
    }

    /// Plays a file through the microphone's path in real time.
    static func simulate(path: String, with analyzer: SpeechAnalyzer, language: String) async -> String {
        let format = await ready(analyzer)
        do {
            let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
            let incoming = file.processingFormat
            let converter = makeConverter(from: incoming, to: format)
            let (inputs, feed) = AsyncStream.makeStream(of: AnalyzerInput.self)
            try await analyzer.start(inputSequence: inputs)
            listening.set()
            output.send(["type": "listening", "locale": language])
            let meter = Meter()
            let chunk: AVAudioFrameCount = 2048
            while file.framePosition < file.length {
                guard let buffer = AVAudioPCMBuffer(pcmFormat: incoming, frameCapacity: chunk) else { break }
                try file.read(into: buffer, frameCount: chunk)
                meter.measure(buffer)
                if let converted = convert(buffer, with: converter, to: format) {
                    feed.yield(AnalyzerInput(buffer: converted))
                }
                try await Task.sleep(for: .seconds(Double(chunk) / incoming.sampleRate))
            }
            feed.finish()
            try await analyzer.finalizeAndFinishThroughEndOfInput()
        } catch {
            fail("file", "Could not play \(path): \(error.localizedDescription)")
        }
        return "stop"
    }

    /// Feeds the microphone to the analyzer until Ruddy says stop or cancel.
    /// Returns "stop", "cancel" or "limit".
    static func listen(with analyzer: SpeechAnalyzer, language: String) async -> String {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            break
        case .notDetermined:
            if await !AVCaptureDevice.requestAccess(for: .audio) {
                fail("mic-denied", "Ruddy is not allowed to use the microphone.")
            }
        default:
            fail("mic-denied", "Ruddy is not allowed to use the microphone.")
        }

        let format = await ready(analyzer)
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let micFormat = input.outputFormat(forBus: 0)
        guard micFormat.sampleRate > 0, micFormat.channelCount > 0 else {
            fail("no-mic", "No microphone was found.")
        }
        let converter = makeConverter(from: micFormat, to: format)

        let (inputs, feed) = AsyncStream.makeStream(of: AnalyzerInput.self)
        let meter = Meter()
        input.installTap(onBus: 0, bufferSize: 2048, format: micFormat) { buffer, _ in
            meter.measure(buffer)
            if let converted = convert(buffer, with: converter, to: format) {
                feed.yield(AnalyzerInput(buffer: converted))
            }
        }
        do {
            try await analyzer.start(inputSequence: inputs)
            engine.prepare()
            try engine.start()
        } catch {
            fail("mic", "Could not start the microphone: \(error.localizedDescription)")
        }
        listening.set()
        output.send(["type": "listening", "locale": language])

        let command = await nextCommand()
        engine.stop()
        input.removeTap(onBus: 0)
        feed.finish()
        if command == "cancel" {
            await analyzer.cancelAndFinishNow()
            return "cancel"
        }
        do {
            try await analyzer.finalizeAndFinishThroughEndOfInput()
        } catch {
            fail("transcribe", "Could not finish the text: \(error.localizedDescription)")
        }
        return command
    }
}

@main
enum Dictate {
    static func main() async {
        var args = Array(CommandLine.arguments.dropFirst())
        var source = Source.microphone
        var localeID: String?
        while !args.isEmpty {
            let arg = args.removeFirst()
            switch arg {
            case "--file" where !args.isEmpty:
                source = .file(args.removeFirst())
            case "--simulate" where !args.isEmpty:
                source = .simulated(args.removeFirst())
            case "--locale" where !args.isEmpty:
                localeID = args.removeFirst()
            default:
                fail("usage", "Unknown option \(arg).")
            }
        }
        guard #available(macOS 26, *) else {
            fail("macos", "Dictation needs macOS 26 or later.")
        }
        if case .microphone = source {
            // Start reading Ruddy's commands now, so a cancel is heard while the model loads.
            _ = commands
        }
        await Session.run(source: source, localeID: localeID)
    }
}
