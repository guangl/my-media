#if os(macOS)
  import CoreAudio
  import Foundation
  import SwiftUI

  struct AudioRoute {
    let name: String
    let channels: Int

    static func bluetoothOutput() -> Bool {
      var output = AudioDeviceID()
      var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
      var size = UInt32(MemoryLayout<AudioDeviceID>.size)
      guard
        AudioObjectGetPropertyData(
          AudioObjectID(kAudioObjectSystemObject), &address,
          0, nil, &size, &output) == noErr
      else { return false }
      var transport = UInt32()
      address.mSelector = kAudioDevicePropertyTransportType
      guard AudioObjectGetPropertyData(output, &address, 0, nil, &size, &transport) == noErr else {
        return false
      }
      return transport == kAudioDeviceTransportTypeBluetooth
        || transport == kAudioDeviceTransportTypeBluetoothLE
    }

    @MainActor static func watchOutput(_ screen: PlayerScreen) async {
      let system = AudioObjectID(kAudioObjectSystemObject)
      var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
      let (events, sink) = AsyncStream<Bool>.makeStream()
      let observer: AudioObjectPropertyListenerBlock = { _, _ in sink.yield(bluetoothOutput()) }
      guard AudioObjectAddPropertyListenerBlock(system, &address, .main, observer) == noErr else {
        return
      }
      defer { AudioObjectRemovePropertyListenerBlock(system, &address, .main, observer) }
      var previous = bluetoothOutput()
      for await connected in events where previous != connected {
        previous = connected
        screen.headphonesChanged(connected)
      }
    }

    static func current() -> AudioRoute? {
      var device = AudioObjectID(kAudioObjectUnknown)
      var property = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
      var size = UInt32(MemoryLayout<AudioObjectID>.size)
      guard
        AudioObjectGetPropertyData(
          AudioObjectID(kAudioObjectSystemObject), &property, 0, nil, &size, &device) == noErr,
        device != kAudioObjectUnknown
      else { return nil }
      property.mSelector = kAudioObjectPropertyName
      var name: Unmanaged<CFString>?
      size = UInt32(MemoryLayout.size(ofValue: name))
      guard AudioObjectGetPropertyData(device, &property, 0, nil, &size, &name) == noErr,
        let label = name?.takeRetainedValue()
      else { return nil }
      property.mSelector = kAudioDevicePropertyStreamConfiguration
      property.mScope = kAudioObjectPropertyScopeOutput
      guard AudioObjectGetPropertyDataSize(device, &property, 0, nil, &size) == noErr,
        size >= MemoryLayout<AudioBufferList>.size
      else { return nil }
      let memory = UnsafeMutableRawPointer.allocate(
        byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
      defer { memory.deallocate() }
      guard AudioObjectGetPropertyData(device, &property, 0, nil, &size, memory) == noErr
      else { return nil }
      let list = UnsafeMutableAudioBufferListPointer(
        memory.assumingMemoryBound(to: AudioBufferList.self))
      let channels = list.reduce(0) { $0 + Int($1.mNumberChannels) }
      return AudioRoute(name: label as String, channels: channels)
    }
  }

#endif

#if os(macOS)
  struct CurrentOutput: View {
    let player: PlayerModel
    @State private var route = ""
    @State private var format = ""
    var body: some View {
      Group {
        LabeledContent("设备", value: route)
        LabeledContent("系统输出", value: format)
      }.task {
        while !Task.isCancelled {
          route = AudioRoute.current()?.name ?? "系统默认"
          format = Self.deviceFormat() ?? "由系统管理"
          try? await Task.sleep(for: .seconds(2))
        }
      }
    }

    static func deviceFormat() -> String? {
      var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
      var device = AudioDeviceID()
      var size = UInt32(MemoryLayout<AudioDeviceID>.size)
      guard
        AudioObjectGetPropertyData(
          AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr
      else { return nil }
      address.mSelector = kAudioDevicePropertyStreams
      address.mScope = kAudioObjectPropertyScopeOutput
      guard AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size) == noErr, size > 0
      else { return nil }
      var streams = [AudioStreamID](
        repeating: 0, count: Int(size) / MemoryLayout<AudioStreamID>.stride)
      guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &streams) == noErr else {
        return nil
      }
      address.mSelector = kAudioStreamPropertyPhysicalFormat
      address.mScope = kAudioObjectPropertyScopeGlobal
      let descriptions = streams.compactMap { id -> String? in
        var value = AudioStreamBasicDescription()
        var length = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        guard AudioObjectGetPropertyData(id, &address, 0, nil, &length, &value) == noErr,
          value.mSampleRate.isFinite, value.mSampleRate > 0
        else { return nil }
        let code = withUnsafeBytes(of: value.mFormatID.bigEndian) {
          String(bytes: $0, encoding: .utf8) ?? "未知"
        }
        let detail =
          value.mFormatID == kAudioFormatLinearPCM ? "PCM \(value.mBitsPerChannel) bit" : code
        return "\(value.mChannelsPerFrame) 声道 · \(Int(value.mSampleRate)) Hz · \(detail)"
      }
      return descriptions.isEmpty ? nil : descriptions.joined(separator: "\n")
    }
  }
#endif
