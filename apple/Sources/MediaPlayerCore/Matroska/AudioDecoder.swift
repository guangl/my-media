import AVFoundation

// The output buffer is handed off once to the audio player node and never
// written again by the demuxer.
struct AudioChunk: @unchecked Sendable {
  let pcm: AVAudioPCMBuffer
}

final class AudioDecoder {
  let input: AVAudioFormat
  let output: AVAudioFormat
  let converter: AVAudioConverter
  let frames: UInt32
  var duration: Double { Double(frames) / output.sampleRate }

  init(track: MatroskaIndex.Track) throws {
    let settings = EBML(track.settings)
    let channels = try settings.number(0x9F)
    let frequency = try settings.children(0x78B5).first ?? settings.required(0xB5)
    var bytes = EBML(frequency)
    let bits = try bytes.integer(frequency.count)
    let rate =
      frequency.count == 4
      ? Double(Float(bitPattern: UInt32(bits))) : Double(bitPattern: UInt64(bits))
    guard channels == 2, [44_100, 48_000].contains(rate), (2...64).contains(track.config.count)
    else { throw MKVError.unsupported }
    let highEfficiency = try !settings.children(0x78B5).isEmpty
    frames = highEfficiency ? 2048 : 1024
    var desc = AudioStreamBasicDescription(
      mSampleRate: rate, mFormatID: highEfficiency ? kAudioFormatMPEG4AAC_HE : kAudioFormatMPEG4AAC,
      mFormatFlags: 0, mBytesPerPacket: 0, mFramesPerPacket: frames, mBytesPerFrame: 0,
      mChannelsPerFrame: 2, mBitsPerChannel: 0, mReserved: 0)
    guard let input = AVAudioFormat(streamDescription: &desc),
      let output = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2),
      let converter = AVAudioConverter(from: input, to: output)
    else { throw MKVError.unsupported }
    converter.magicCookie = track.config
    self.input = input
    self.output = output
    self.converter = converter
  }

  func decode(_ data: Data, trim: Int) throws -> AudioChunk? {
    guard (1...65536).contains(data.count),
      let buffer = AVAudioPCMBuffer(pcmFormat: output, frameCapacity: frames)
    else { throw MKVError.malformed }
    let packet = AVAudioCompressedBuffer(
      format: input, packetCapacity: 1, maximumPacketSize: data.count)
    data.copyBytes(to: packet.data.assumingMemoryBound(to: UInt8.self), count: data.count)
    packet.packetCount = 1
    packet.byteLength = UInt32(data.count)
    packet.packetDescriptions?[0] = AudioStreamPacketDescription(
      mStartOffset: 0, mVariableFramesInPacket: 0, mDataByteSize: UInt32(data.count))
    var error: NSError?
    var sent = false
    let status = converter.convert(to: buffer, error: &error) { _, state in
      if sent {
        state.pointee = .noDataNow
        return nil
      }
      sent = true
      state.pointee = .haveData
      return packet
    }
    guard status != .error, buffer.frameLength > 0, let samples = buffer.floatChannelData
    else { throw MKVError.decoder }
    guard trim < buffer.frameLength else { return nil }
    if trim > 0 {
      buffer.frameLength -= UInt32(trim)
      for channel in 0..<2 {
        memmove(
          samples[channel], samples[channel] + trim,
          Int(buffer.frameLength) * MemoryLayout<Float>.size)
      }
    }
    return AudioChunk(pcm: buffer)
  }
}
