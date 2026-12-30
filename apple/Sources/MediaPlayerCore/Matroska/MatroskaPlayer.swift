import AVFoundation
import CoreImage

@MainActor public final class MatroskaPlayer {
  public let display = AVSampleBufferDisplayLayer()
  private let synchronizer = AVSampleBufferRenderSynchronizer()
  private let receiver: AVSampleBufferVideoRenderer.Receiver
  public let size: CGSize
  private let buffer: DirectBuffer
  private let index: MatroskaIndex
  private(set) var output: MatroskaOutput?
  private var feed: Task<Void, Never>?
  private var render: Task<Void, Never>?
  private var rate: Float = 0
  private var volume: Float = 1
  public private(set) var failed = false
  public var current: Double { output?.current ?? 0 }
  public var ready: Bool { output?.ready == true }
  public var ended: Bool { output?.ended == true }
  public var ahead: Double { output?.ahead ?? 0 }

  public init(buffer: DirectBuffer, audioIndex: Int) async throws {
    self.buffer = buffer
    index = try await MatroskaIndex.open(buffer, audio: audioIndex)
    let settings = EBML(index.video.settings)
    size = try CGSize(width: settings.number(0xB0), height: settings.number(0xBA))
    receiver = synchronizer.sampleBufferReceiver(adding: display.sampleBufferRenderer)
    display.videoGravity = .resizeAspect
  }

  public func update(rate: Float, volume: Float) {
    self.rate = rate
    self.volume = volume
    do { try output?.update(rate: rate, volume: volume) } catch { fail() }
  }

  public func seek(to target: Double) {
    reset()
    guard target.isFinite, target >= 0, target < 1e8 else {
      fail()
      return
    }
    failed = false
    let timeline = MatroskaOutput(target: target, receiver: receiver)
    output = timeline
    feed = Task { [weak self, buffer, index] in
      do {
        let decoder = try MatroskaDecoder(buffer, index: index, start: target)
        while !Task.isCancelled, self != nil {
          if !timeline.needsInput {
            try await Task.sleep(for: .milliseconds(15))
            continue
          }
          let batch = try await decoder.next()
          try Task.checkCancellation()
          try timeline.append(batch)
          if let self { try timeline.update(rate: rate, volume: volume) }
          if batch.ended { return }
        }
      } catch {
        if !Task.isCancelled { self?.fail() }
      }
    }
    startRendering(timeline)
  }

  private func startRendering(_ timeline: MatroskaOutput) {
    render = Task { [weak self] in
      do {
        while !Task.isCancelled, self != nil, !timeline.ended {
          if self?.rate == 0 {
            try await Task.sleep(for: .milliseconds(60))
            continue
          }
          try timeline.render()
          try await Task.sleep(for: .milliseconds(6))
        }
      } catch {
        if !Task.isCancelled { self?.fail() }
      }
    }
  }

  private func fail() {
    failed = true
    reset()
  }

  private func reset() {
    feed?.cancel()
    render?.cancel()
    output?.stop()
    output = nil
  }

  public func stop() {
    reset()
    buffer.stop()
  }

  public func promote(capacity: Int) { buffer.promote(capacity: capacity) }

  public func preview(at time: Double) async throws -> CGImage {
    let decoder = try MatroskaDecoder(buffer, index: index, start: time)
    return try await decoder.thumbnail()
  }
}

extension MatroskaDecoder {
  func thumbnail() async throws -> CGImage {
    var frames = [VideoFrame]()
    while frames.count < 8 {
      let batch = try await next()
      frames += batch.video
      if batch.ended { break }
    }
    try Task.checkCancellation()
    guard let frame = frames.min(by: { $0.time < $1.time }) else { throw MKVError.timeline }
    let image = CIImage(cvPixelBuffer: frame.image)
    let scale = min(1, 320 / image.extent.width)
    let scaled = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
    guard let thumbnail = CIContext().createCGImage(scaled, from: scaled.extent)
    else { throw MKVError.decoder }
    return thumbnail
  }
}
