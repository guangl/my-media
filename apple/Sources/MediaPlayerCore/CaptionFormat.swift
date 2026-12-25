import Foundation

/// Classify the source before choosing a text decoder or a bitmap renderer.
public enum CaptionFormat: Sendable {
  case subRip, webVTT, styled, plain, pgs, vobSub, matroska

  public init?(filename: String) {
    switch (filename as NSString).pathExtension.lowercased() {
    case "srt": self = .subRip
    case "vtt": self = .webVTT
    case "ass", "ssa": self = .styled
    case "sup": self = .pgs
    case "idx": self = .vobSub
    case "mks": self = .matroska
    default: return nil
    }
  }

  public init?(codec: String) {
    switch codec.lowercased() {
    case "subrip": self = .subRip
    case "webvtt": self = .webVTT
    case "ass", "ssa": self = .styled
    case "mov_text", "text": self = .plain
    case "hdmv_pgs_subtitle", "sup": self = .pgs
    case "dvd_subtitle", "idx": self = .vobSub
    default: return nil
    }
  }

  public var isBitmap: Bool { self == .pgs || self == .vobSub }
  public var isText: Bool { !isBitmap && self != .matroska }
  public var isPlain: Bool { isText && self != .styled }
  public var fileLimit: Int { (self == .pgs || self == .matroska ? 128 : 8) << 20 }
}
