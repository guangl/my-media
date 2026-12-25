import AVFoundation
import Foundation

/// A resolved URL and its delivery method. The host owns discovery and authorization.
public struct MediaSource: Sendable {
  public enum Delivery: Sendable { case file, progressive, hls }
  public let url: URL
  public let delivery: Delivery

  public init(url: URL) {
    self.url = url
    if ["m3u8", "m3u"].contains(url.pathExtension.lowercased()) {
      delivery = .hls
    } else {
      delivery = url.isFileURL ? .file : .progressive
    }
  }

  @MainActor public func item(buffer: DirectBuffer? = nil, forwardSeconds: Double = 0)
    -> AVPlayerItem
  {
    let item = (delivery == .progressive ? buffer?.item() : nil) ?? AVPlayerItem(url: url)
    item.appliesPerFrameHDRDisplayMetadata = true
    item.audioTimePitchAlgorithm = .spectral
    item.preferredForwardBufferDuration = forwardSeconds
    return item
  }
}
