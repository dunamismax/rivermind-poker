import CommonCrypto
import Foundation

/// The table voice code (P8.2), as `web/src/lib/voice/voice-code.ts` makes it: four
/// words that everyone in one epoch of a table's group sees alike, from the MLS epoch
/// authenticator stretched by a chain of short PBKDF2-SHA256 rounds, each fed the last
/// one's output. The words and constants are `VoiceCodeWords.swift`, written by
/// `pnpm protocol:swift` from the TypeScript, so a phone and a page in one group show
/// the same four words.
public enum VoiceCode {
    static let bitsAWord = 11

    /// The four words for an epoch's authenticator. About 600,000 iterations of
    /// HMAC-SHA256: call it off the main thread.
    public static func code(authenticator: Data) -> [String] {
        let salt = Array(salt.utf8)
        var stretched = [UInt8](authenticator)
        for _ in 0..<rounds {
            var next = [UInt8](repeating: 0, count: 32)
            let status = stretched.withUnsafeBufferPointer { password in
                password.withMemoryRebound(to: Int8.self) { password in
                    CCKeyDerivationPBKDF(
                        CCPBKDFAlgorithm(kCCPBKDF2), password.baseAddress, password.count, salt, salt.count,
                        CCPseudoRandomAlgorithm(kCCPRFHmacAlgSHA256), UInt32(iterationsARound), &next, next.count)
                }
            }
            precondition(status == kCCSuccess, "PBKDF2 failed: \(status)")
            stretched = next
        }
        // The first 44 bits, eleven a word, first word first.
        var value = stretched.prefix(6).reduce(UInt64(0)) { ($0 << 8) | UInt64($1) }
        value >>= UInt64(48 - words * bitsAWord)
        var code: [String] = []
        for _ in 0..<words {
            code.insert(list[Int(value & 2047)], at: 0)
            value >>= UInt64(bitsAWord)
        }
        return code
    }
}
