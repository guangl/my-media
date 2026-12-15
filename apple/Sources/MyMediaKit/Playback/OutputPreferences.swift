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
    let deinterlace: Bool
    let sharpen: Bool
    let denoise: Bool

    init(defaults: UserDefaults = .standard) {
      channels = Channels(rawValue: defaults.string(forKey: "localChannels") ?? "") ?? .automatic
      passthrough = defaults.bool(forKey: "localPassthrough")
      deinterlace = defaults.bool(forKey: "localDeinterlace")
      sharpen = defaults.bool(forKey: "localSharpen")
      denoise = defaults.bool(forKey: "localDenoise")
    }

    var filters: String {
      var filters = [String]()
      if denoise { filters.append("hqdn3d=2:1.5:3:2.25") }
      if sharpen { filters.append("unsharp=5:5:0.6:5:5:0") }
      return filters.isEmpty ? "" : "lavfi=[" + filters.joined(separator: ",") + "]"
    }

    var bitstream: String {
      passthrough && channels != .stereo ? "ac3,eac3,dts,dts-hd,truehd" : ""
    }

    @MainActor func apply(to engine: MPV) {
      engine.set("audio-channels", channels.setting)
      engine.set("audio-spdif", bitstream)
      engine.set("deinterlace", deinterlace ? "auto" : "no")
      engine.set("vf", filters)
    }
  }

  struct LocalOutputControls: View {
    @AppStorage("localChannels") private var channels = OutputPreferences.Channels.automatic
    @AppStorage("localPassthrough") private var passthrough = false
    @AppStorage("localDeinterlace") private var deinterlace = false
    @AppStorage("localSharpen") private var sharpen = false
    @AppStorage("localDenoise") private var denoise = false
    let player: PlayerModel

    var body: some View {
      Section {
        Picker("声道", selection: $channels) {
          ForEach(OutputPreferences.Channels.allCases, id: \.self) { mode in
            Text(mode.rawValue).tag(mode)
          }
        }
        Toggle("尝试音频源码直通", isOn: $passthrough).disabled(channels == .stereo)
        Toggle("自动反交错", isOn: $deinterlace)
        Toggle("轻度锐化", isOn: $sharpen)
        Toggle("轻度降噪", isOn: $denoise)
        Button("重新加载并应用") {
          player.endPreload()
          player.reload()
        }
      } header: {
        Text("此 Mac 的音画输出")
      } footer: {
        Text("重新加载或下次打开时生效。直通需要兼容的音响和连接，可能限制音量和倍速控制。滤镜会增加解码负担。")
      }
    }
  }
#endif
