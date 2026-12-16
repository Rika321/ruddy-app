import Foundation
import Speech

/// The Mandarin model recognizes language boundaries inside a sentence. Where it
/// hears English, use the US recognizer's spelling for the same stretch of audio.
@available(macOS 26, *)
enum Bilingual {
    private struct Word {
        let text: String
        let start: Double
        let end: Double
        let confidence: Double

        static func words(in text: AttributedString) -> [Word] {
            text.runs.map { run in
                Word(text: String(text[run.range].characters),
                     start: run.audioTimeRange?.start.seconds ?? .nan,
                     end: run.audioTimeRange?.end.seconds ?? .nan,
                     confidence: run.transcriptionConfidence ?? 0)
            }
        }

        var latin: Bool { text.contains { $0.isASCII && $0.isLetter } }
        var middle: Double { (start + end) / 2 }
    }

    static func collect(mandarin: SpeechTranscriber, english: DictationTranscriber) async throws -> String {
        // Results on the two streams can end at different times. Never pair them by index.
        async let alternatives = englishWords(english)
        var words: [Word] = []
        var preview = ""
        for try await result in mandarin.results {
            let text = String(result.text.characters)
            // Only final results have per-word times. Keep the preview provisional until both settle.
            output.send(["type": "text", "final": "", "volatile": preview + text])
            if result.isFinal {
                preview += text
                words += Word.words(in: result.text)
            }
        }
        return try await merge(words, english: alternatives)
    }

    private static func englishWords(_ transcriber: DictationTranscriber) async throws -> [Word] {
        var words: [Word] = []
        for try await result in transcriber.results where result.isFinal {
            words += Word.words(in: result.text)
        }
        return words
    }

    private static func merge(_ words: [Word], english: [Word]) -> String {
        let original = words.map(\.text).joined()
        if original.range(of: #"\p{Han}"#, options: .regularExpression) == nil, !english.isEmpty {
            return english.map(\.text).joined()
        }
        var result = ""
        var index = 0
        var candidates = english.filter { $0.latin && $0.middle.isFinite }[...]
        while index < words.count {
            let first = words[index]
            index += 1
            guard first.latin else {
                result += first.text
                continue
            }
            let start = index - 1
            while index < words.count && words[index].latin { index += 1 }
            let span = words[start..<index]
            let end = words[index - 1].end
            let source = span.map(\.text).joined()
            guard first.start < end else {
                result += source
                continue
            }
            candidates = candidates.drop { $0.middle < first.start }
            var matches = candidates.prefix { $0.middle < end }
            // A short, uncertain word at either edge can be part of the adjacent Mandarin.
            while matches.count > span.count, let last = matches.last, last.confidence < 0.4 { matches.removeLast() }
            while matches.count > span.count, let lead = matches.first, lead.start < first.start, lead.confidence < 0.4 {
                matches.removeFirst()
            }
            let replacement = matches.map { $0.text.trimmingCharacters(in: .whitespaces) }.joined(separator: " ")
            // Ignore stray phonetic guesses and partial coverage. Retain the original
            // punctuation and casing when the recognizers agree on the spelling.
            let confidence = matches.reduce(0) { $0 + $1.confidence } / Double(max(1, matches.count))
            let originalConfidence = span.reduce(0) { $0 + $1.confidence } / Double(span.count)
            let coverage = matches.reduce(0.0) { $0 + min(end, $1.end) - max(first.start, $1.start) }
            // One recognizer may count the pause before a single word as part of it.
            // Compare to the shorter word, but don't replace a phrase with a tiny fragment.
            var duration = end - first.start
            if span.count == 1, matches.count == 1, let match = matches.first {
                duration = min(duration, max(duration / 2, match.end - match.start))
            }
            // Give the English specialist more weight when the primary model is unsure.
            let threshold = originalConfidence < 0.55 ? 0.2 : 0.4
            if coverage >= duration * 0.5, confidence >= threshold,
               source.trimmingCharacters(in: .whitespaces).lowercased() != replacement.lowercased() {
                result += replacement
            } else {
                result += source
            }
        }
        return result
            .replacingOccurrences(of: #" +([，。！？、；：])"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"(\p{Han})([A-Za-z])"#, with: "$1 $2", options: .regularExpression)
            .replacingOccurrences(of: #"([A-Za-z])(\p{Han})"#, with: "$1 $2", options: .regularExpression)
    }
}
