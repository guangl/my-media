import Foundation
import MyMediaAPI
import MyMediaTransport
import SwiftProtobuf
import VideoToolbox

typealias SessionInfo = Mymedia_V1_PlaybackResponse
typealias WatchRequest = Mymedia_V1_WatchStateRequest
typealias WatchReply = Mymedia_V1_WatchStateResponse

struct PlaybackClient: Sendable {
  let address: String

  static func playbackHeaders(
    _ request: Mymedia_V1_PlaybackRequest, hardwareAV1: Bool
  ) -> Headers {
    guard hardwareAV1, request.player == "apple", request.mode == "auto", !request.download else {
      return [:]
    }
    return ["x-mymedia-av1": ["hardware"]]
  }

  func start(
    _ id: String, engine: String, mode: String = "auto", audio: UInt32 = 0, download: Bool = false,
    angle: UInt32 = 0, title: String = ""
  ) async throws
    -> SessionInfo
  {
    let service = try SystemRPC(address)
    var request = Mymedia_V1_PlaybackRequest()
    request.itemID = id
    request.player = engine
    request.download = download
    request.mode = mode
    request.audio = audio
    request.discAngle = angle
    request.discTitle = title
    #if os(iOS)
      request.device = "iPhone"
    #else
      request.device = "Mac"
    #endif
    let headers = Self.playbackHeaders(
      request, hardwareAV1: VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1))
    return try await service.playback(request: request, headers: headers)
  }

  func watch(_ request: WatchRequest) async throws -> WatchReply {
    try await watch(request, headers: [:])
  }

  func watch(_ request: WatchRequest, headers: Headers) async throws -> WatchReply {
    try await SystemRPC(address).watchState(request: request, headers: headers)
  }

  func records(
    _ action: String, item: String = "", after: String = "", interval: DateInterval? = nil
  ) async throws -> WatchReply {
    var req = WatchRequest()
    req.action = action
    req.itemID = item
    req.after = after
    if let interval {
      req.historyFrom = interval.start.timeIntervalSince1970
      req.historyUntil = interval.end.timeIntervalSince1970
    }
    return try await watch(req)
  }

  enum Fault: String, Sendable {
    case native, buffer, decoder, software, stall, audioOutput, videoOutput, format, loading
  }

  func report(_ fault: Fault, session: String) async {
    var req = WatchRequest()
    req.action = "fault"
    req.session = session
    _ = try? await watch(req, headers: ["x-mymedia-playback-fault": [fault.rawValue]])
  }

  func close(_ session: String) async {
    var req = WatchRequest()
    req.action = "close"
    req.session = session
    _ = try? await watch(req)
  }

  func mediaURL(_ info: SessionInfo) throws -> URL {
    guard let url = URL(string: address), info.url.hasPrefix("/play/"), !info.url.contains("..")
    else { throw URLError(.badURL) }
    return url.appending(path: String(info.url.dropFirst()))
  }
}

#if os(iOS) && DEBUG
  extension PlaybackClient {
    var handsetProbe: Clip? {
      let env = ProcessInfo.processInfo.environment
      guard env["MYMEDIA_PROBE_URL"] == address,
        let item = env["MYMEDIA_PROBE_ITEM"], UUID(uuidString: item) != nil
      else { return nil }
      var clip = Clip()
      clip.id = item
      clip.title = "播放验收"
      return clip
    }
  }
#endif
