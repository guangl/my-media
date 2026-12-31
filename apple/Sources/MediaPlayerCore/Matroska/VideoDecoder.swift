import AVFoundation
import VideoToolbox
import os

// Frames cross from the decoder actor to the display layer as immutable images.
struct VideoFrame: @unchecked Sendable {
  let time: Double
  let image: CVPixelBuffer
}

final class VideoDecoder {
  // Keep the app hardware-only. Offscreen decoder tests can also run in a VM.
  @TaskLocal static var requireHardware = true
  let session: VTDecompressionSession
  let format: CMVideoFormatDescription
  let size: CGSize

  init(track: MatroskaIndex.Track) throws {
    let settings = EBML(track.settings)
    let width = try settings.number(0xB0)
    let height = try settings.number(0xBA)
    guard (1...1920).contains(width), (1...1088).contains(height),
      (8...65536).contains(track.config.count), track.config.first == 1
    else { throw MKVError.unsupported }
    size = CGSize(width: width, height: height)
    let extensions = [
      kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: ["avcC": track.config]
    ]
    var description: CMVideoFormatDescription?
    guard
      CMVideoFormatDescriptionCreate(
        allocator: nil, codecType: kCMVideoCodecType_H264, width: Int32(width),
        height: Int32(height),
        extensions: extensions as CFDictionary, formatDescriptionOut: &description) == noErr,
      let description
    else { throw MKVError.decoder }
    format = description
    var decoder: VTDecompressionSession?
    let spec = [
      kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: Self.requireHardware
    ]
    guard
      VTDecompressionSessionCreate(
        allocator: nil, formatDescription: description, decoderSpecification: spec as CFDictionary,
        imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &decoder)
        == noErr,
      let decoder
    else { throw MKVError.decoder }
    var hardware: Unmanaged<CFBoolean>?
    let status = VTSessionCopyProperty(
      decoder, key: kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder,
      allocator: nil, valueOut: &hardware)
    let accelerated = hardware.map { CFBooleanGetValue($0.takeRetainedValue()) } ?? false
    if Self.requireHardware && (status != noErr || !accelerated) {
      VTDecompressionSessionInvalidate(decoder)
      throw MKVError.unsupported
    }
    session = decoder
  }

  deinit { VTDecompressionSessionInvalidate(session) }

  func decode(_ data: Data, time: Double, preroll: Bool) throws -> VideoFrame? {
    guard !data.isEmpty else { throw MKVError.malformed }
    var block: CMBlockBuffer?
    guard
      CMBlockBufferCreateWithMemoryBlock(
        allocator: nil, memoryBlock: nil, blockLength: data.count, blockAllocator: nil,
        customBlockSource: nil, offsetToData: 0, dataLength: data.count, flags: 0,
        blockBufferOut: &block) == noErr, let block
    else { throw MKVError.decoder }
    let status = data.withUnsafeBytes { bytes in
      guard let address = bytes.baseAddress else { return OSStatus(-1) }
      return CMBlockBufferReplaceDataBytes(
        with: address, blockBuffer: block,
        offsetIntoDestination: 0, dataLength: bytes.count)
    }
    var sample: CMSampleBuffer?
    var length = data.count
    var timing = CMSampleTimingInfo(
      duration: .invalid,
      presentationTimeStamp: CMTime(seconds: time, preferredTimescale: 1_000_000),
      decodeTimeStamp: .invalid)
    guard status == noErr,
      CMSampleBufferCreateReady(
        allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1,
        sampleTimingEntryCount: 1, sampleTimingArray: &timing, sampleSizeEntryCount: 1,
        sampleSizeArray: &length, sampleBufferOut: &sample) == noErr, let sample
    else { throw MKVError.decoder }
    if preroll {
      // Reference frames must be decoded, but do not allocate display surfaces for them.
      let result = VTDecompressionSessionDecodeFrame(
        session, sampleBuffer: sample,
        flags: [._EnableAsynchronousDecompression, ._DoNotOutputFrame], infoFlagsOut: nil
      ) { _, _, _, _, _ in }
      guard result == noErr else { throw MKVError.decoder }
      return nil
    }
    // Synchronous output keeps decoder ownership on this worker, never the main actor.
    let result = OSAllocatedUnfairLock<VideoFrame?>(initialState: nil)
    let decoded = VTDecompressionSessionDecodeFrame(
      session, sampleBuffer: sample, flags: [],
      infoFlagsOut: nil
    ) { status, _, image, _, _ in
      if status == noErr, let image {
        let frame = VideoFrame(time: time, image: image)
        result.withLock { $0 = frame }
      }
    }
    guard decoded == noErr, let frame = result.withLock({ $0 }) else { throw MKVError.decoder }
    return frame
  }
}
