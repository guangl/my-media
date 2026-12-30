import AVFoundation

// The node's consumed input samples already account for time stretching.
// Drive presentation from that clock instead of advancing a second timer.
@MainActor final class MatroskaOutput {
  let engine = AVAudioEngine()
  private let node = AVAudioPlayerNode()
  let pitch = AVAudioUnitTimePitch()
  private var sampleRate = 0.0
  private var scheduled = 0.0
  private var position = 0.0
  private var images = [VideoFrame]()
  private var hasImage = false
  private var eof = false
  let target: Double
  let receiver: AVSampleBufferVideoRenderer.Receiver

  init(target: Double, receiver: AVSampleBufferVideoRenderer.Receiver) {
    self.target = target
    self.receiver = receiver
    engine.attach(node)
    engine.attach(pitch)
  }

  var ready: Bool { hasImage && scheduled > 0 }
  var current: Double { target + position }
  var ahead: Double { max(0, scheduled - position) }
  var ended: Bool { eof && ready && ahead < 0.005 }
  var needsInput: Bool { !eof && images.count < 23 && ahead < 1.5 }

  func stop() {
    node.stop()
    engine.stop()
    images.removeAll()
    receiver.flush()
  }

  func update(rate: Float, volume: Float) throws {
    engine.mainMixerNode.outputVolume = volume
    if rate == 0 {
      if node.isPlaying { node.pause() }
      return
    }
    if pitch.rate != rate { pitch.rate = rate }
    guard ready, !ended, !node.isPlaying, eof || ahead > 0.24 else { return }
    if !engine.isRunning { try engine.start() }
    try node.playAudio()
  }

  func append(_ batch: DecodedBatch) throws {
    for chunk in batch.audio {
      let pcm = chunk.pcm
      if sampleRate == 0 {
        sampleRate = pcm.format.sampleRate
        try engine.connectNode(node, to: pitch, format: pcm.format)
        try engine.connectNode(pitch, to: engine.mainMixerNode, format: pcm.format)
      }
      node.scheduleBuffer(pcm)
      scheduled += Double(pcm.frameLength) / sampleRate
    }
    images.append(contentsOf: batch.video)
    images.sort { $0.time < $1.time }
    eof = batch.ended
    if !hasImage, let first = images.first, images.count >= 8 || eof {
      guard first.time - target < 0.15 else { throw MKVError.timeline }
      try present(images.removeFirst())
      hasImage = true
    }
    if !ready && (eof || !needsInput) { throw MKVError.timeline }
  }

  func render() throws {
    guard ready else { return }
    if let stamp = node.lastRenderTime, let clock = node.playerTime(forNodeTime: stamp) {
      position = min(scheduled, max(position, Double(clock.sampleTime) / sampleRate))
    }
    if !eof && ahead < 0.05 && node.isPlaying { node.pause() }
    if let last = images.lastIndex(where: { $0.time <= current }) {
      let frame = images[last]
      images.removeFirst(last + 1)
      try present(frame)
    }
  }

  private func present(_ frame: VideoFrame) throws {
    var format: CMVideoFormatDescription?
    var sample: CMSampleBuffer?
    var timing = CMSampleTimingInfo(
      duration: .invalid,
      presentationTimeStamp: CMTime(seconds: frame.time, preferredTimescale: 1_000_000),
      decodeTimeStamp: .invalid)
    guard
      CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: nil, imageBuffer: frame.image,
        formatDescriptionOut: &format) == noErr, let format,
      CMSampleBufferCreateReadyWithImageBuffer(
        allocator: nil, imageBuffer: frame.image,
        formatDescription: format, sampleTiming: &timing, sampleBufferOut: &sample) == noErr,
      let sample
    else { throw MKVError.decoder }
    var ready = CMReadySampleBuffer(unsafeBuffer: sample)
    ready.sampleProperties[0].attachments.displayImmediately = true
    guard case .enqueued = receiver.enqueueImmediately(ready) else { throw MKVError.decoder }
  }
}
