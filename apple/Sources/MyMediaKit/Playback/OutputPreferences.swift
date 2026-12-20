#if os(macOS)
  import CoreAudio
  import Foundation
  import SwiftUI

  struct AudioRoute {
    let name: String
    let channels: Int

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

  struct OutputPreferences: Equatable {
    enum Channels: String, CaseIterable {
      case automatic = "自动协商"
      case stereo = "立体声"
      case surround = "保留多声道"

      var setting: String {
        switch self {
        case .automatic: "auto-safe"
        case .stereo: "stereo"
        case .surround: "auto"
        }
      }
    }

    let channels: Channels
    let passthrough: Bool

    init(defaults: UserDefaults = .standard) {
      channels = Channels(rawValue: defaults.string(forKey: "localChannels") ?? "") ?? .automatic
      passthrough = defaults.bool(forKey: "localPassthrough")
    }

    var bitstream: String {
      passthrough && channels != .stereo ? "ac3,eac3,dts,dts-hd,truehd" : ""
    }

    @MainActor func apply(to engine: MPV) {
      engine.set("audio-channels", channels.setting)
      engine.set("audio-spdif", bitstream)
    }
  }

  struct LocalOutputControls: View {
    @AppStorage("localChannels") private var channels = OutputPreferences.Channels.automatic
    @AppStorage("localPassthrough") private var passthrough = false
    @State private var route: AudioRoute?

    var body: some View {
      Section {
        if let route {
          LabeledContent("系统输出", value: "\(route.name) · \(route.channels) 声道")
        }
        Picker("声道", selection: $channels) {
          ForEach(OutputPreferences.Channels.allCases, id: \.self) { mode in
            Text(mode.rawValue).tag(mode)
          }
        }
        Toggle(
          "尝试音频源码直通",
          isOn: Binding(
            get: { channels != .stereo && passthrough }, set: { passthrough = $0 }
          )
        ).disabled(channels == .stereo)
      } header: {
        Text("家庭影院")
      } footer: {
        Text("仅此 Mac 生效。下次使用 libmpv 播放时应用，系统播放器遵循系统输出。源码直通需要兼容的音响，可能限制音量和倍速。")
      }
      .task { route = AudioRoute.current() }
    }
  }
#endif

#if os(macOS)
  struct CurrentOutput: View {
    let player: PlayerModel
    @State private var route = ""
    @State private var format = ""
    @State private var stream = ""
    var body: some View {
      Group {
        LabeledContent("设备", value: route)
        LabeledContent("系统输出", value: format)
        if !stream.isEmpty { LabeledContent("播放器输出", value: stream) }
      }.task {
        while !Task.isCancelled {
          route = AudioRoute.current()?.name ?? "系统默认"
          format = Self.deviceFormat() ?? "由系统管理"
          if let mpv = player.mpv {
            stream = [
              mpv.text("audio-out-params/hr-channels"),
              mpv.text("audio-out-params/samplerate").map { $0 + " Hz" },
              mpv.text("audio-out-params/format"),
            ].compactMap { $0 }.joined(separator: " · ")
          } else {
            stream = ""
          }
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
          String(decoding: $0, as: UTF8.self)
        }
        let detail =
          value.mFormatID == kAudioFormatLinearPCM ? "PCM \(value.mBitsPerChannel) bit" : code
        return "\(value.mChannelsPerFrame) 声道 · \(Int(value.mSampleRate)) Hz · \(detail)"
      }
      return descriptions.isEmpty ? nil : descriptions.joined(separator: "\n")
    }
  }
#endif
