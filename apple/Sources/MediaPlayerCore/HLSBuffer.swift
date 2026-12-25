import Foundation
import Network

// Only MyMedia's VOD playlists have numbered segments and a single optional map.
struct HLSWindow {
  struct Part {
    let name: String
    let start: Double
    let end: Double
  }

  let parts: [Part]
  private(set) var stored: [String: Data] = [:]
  private(set) var bytes = 0
  var capacity: Int

  init(playlist: Data, capacity: Int) throws {
    var parsed = [Part]()
    var duration: Double?
    guard let text = String(data: playlist, encoding: .utf8),
      text.hasPrefix("#EXTM3U")
    else { throw URLError(.cannotParseResponse) }
    for line in text.split(whereSeparator: \.isNewline) {
      if line.hasPrefix("#EXTINF:") {
        duration = Double(line.dropFirst(8).prefix { $0 != "," })
      } else if !line.hasPrefix("#") {
        let start = parsed.last?.end ?? 0
        guard let length = duration, length.isFinite, length > 0,
          line == "\(parsed.count).ts" || line == "\(parsed.count).m4s"
        else { throw URLError(.cannotParseResponse) }
        parsed.append(Part(name: String(line), start: start, end: start + length))
        duration = nil
      }
    }
    guard !parsed.isEmpty else { throw URLError(.cannotParseResponse) }
    parts = parsed
    self.capacity = capacity
  }

  mutating func insert(_ data: Data, for name: String) {
    guard stored[name] == nil, data.count <= capacity - bytes else { return }
    stored[name] = data
    bytes += data.count
  }

  mutating func advance(to time: Double, target: Double) -> (seconds: Double, next: String?) {
    let range = parts.lazy.drop { $0.end <= time }.prefix { $0.start < time + target }
    let keep = Set(range.map(\.name))
    for key in stored.keys where !keep.contains(key) {
      bytes -= stored.removeValue(forKey: key)?.count ?? 0
    }
    var end = time
    for part in range {
      guard stored[part.name] != nil else { return (end - time, part.name) }
      end = part.end
    }
    return (end - time, nil)
  }
}

// AVPlayer can stop reading well before its requested forward duration.
// Serve the same session's relative segment URLs over a private loopback port.
@MainActor public final class HLSBuffer {
  private let download: @MainActor (URL) async throws -> Data
  private let origin: URL
  private let listener: NWListener
  private let prefix = "/\(UUID().uuidString)/"
  private let playlist: Data
  private var window: HLSWindow
  private let mode: String
  private let history = SeekCache<String>()
  public var capacity: Int { window.capacity }

  public func promote(capacity: Int) {
    window.capacity = max(window.capacity, capacity)
    history.configure(mode: mode, forwardCapacity: window.capacity)
  }
  private var pending = [String: Task<Data, Error>]()
  public private(set) var prefetch: Task<Void, Never>?
  private var position = 0.0
  private var target = 0.0
  private var stopped = false
  public private(set) var url: URL?
  private var active = false
  private var retryAfter = ContinuousClock.now
  private var oversized: (name: String, bytes: Int)?

  public init(
    origin: URL, capacity: Int, mode: String = "memory", playlist: Data,
    download: @escaping @MainActor (URL) async throws -> Data = { url in
      let (data, response) = try await URLSession.shared.data(from: url)
      guard (response as? HTTPURLResponse)?.statusCode == 200, !data.isEmpty else {
        throw URLError(.badServerResponse)
      }
      return data
    }
  ) throws {
    self.mode = mode
    history.configure(mode: mode, forwardCapacity: capacity)
    self.download = download
    self.origin = origin
    self.playlist = playlist
    window = try HLSWindow(playlist: playlist, capacity: capacity)
    let parameters = NWParameters.tcp
    parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
    listener = try NWListener(using: parameters)
  }

  public func start() async throws {
    listener.newConnectionHandler = { [weak self] connection in
      connection.start(queue: .main)
      Task { @MainActor in
        guard let self else {
          connection.cancel()
          return
        }
        self.receive(connection, Data())
      }
    }
    listener.start(queue: .main)
    for _ in 0..<50 {
      if case .ready = listener.state, let port = listener.port, port.rawValue > 0 {
        url = URL(string: "http://127.0.0.1:\(port.rawValue)\(prefix)index.m3u8")
        return
      }
      try await Task.sleep(for: .milliseconds(10))
    }
    throw URLError(.cannotConnectToHost)
  }

  public func suspend() {
    active = false
  }

  public func stop() {
    stopped = true
    history.stop()
    listener.cancel()
    prefetch?.cancel()
    for task in pending.values { task.cancel() }
  }

  public func update(time: Double, seconds: Double, playing: Bool) -> Double {
    guard time.isFinite, time >= 0, !stopped else { return 0 }
    position = time
    target = seconds
    let available = window.advance(to: time, target: seconds)
    active = playing
    if playing && available.next != nil && prefetch == nil && ContinuousClock.now >= retryAfter {
      prefetch = Task { [weak self] in
        guard let self else { return }
        defer { prefetch = nil }
        while active && !Task.isCancelled,
          let next = window.advance(to: position, target: target).next
        {
          if let oversized, oversized.name == next,
            oversized.bytes > window.capacity - window.bytes
          {
            return
          }
          do {
            _ = try await fetch(next)
            guard window.stored[next] != nil else { return }
          } catch {
            retryAfter = .now + .seconds(3)
            return
          }
        }
      }
    }
    return available.seconds
  }

  private func fetch(_ name: String) async throws -> Data {
    guard !stopped else { throw URLError(.cancelled) }
    if let data = window.stored[name] { return data }
    if let data = history.read(name) {
      if name != "init.mp4" { window.insert(data, for: name) }
      return data
    }
    if let task = pending[name] { return try await task.value }
    let source = origin.deletingLastPathComponent().appendingPathComponent(name)
    let disk = mode == "disk" || (mode == "hybrid" && window.bytes >= 16 << 20)
    let task = Task {
      let data = try await download(source)
      guard disk, name != "init.mp4" else { return data }
      // Disk pressure must not turn a successful playback read into a failure.
      return (try? await DirectBuffer.mapped(data)) ?? data
    }
    pending[name] = task
    defer { pending[name] = nil }
    let data = try await task.value
    guard !stopped else { throw URLError(.cancelled) }
    history.store(data, for: name)
    if name != "init.mp4" {
      window.insert(data, for: name)
      if window.stored[name] == nil { oversized = (name, data.count) }
    }
    return data
  }

  private func receive(_ connection: NWConnection, _ previous: Data) {
    connection.receive(
      minimumIncompleteLength: 1, maximumLength: 8192
    ) { [weak self] chunk, _, done, error in
      Task { @MainActor in
        guard let self, let chunk, error == nil, previous.count + chunk.count <= 16384 else {
          connection.cancel()
          return
        }
        let request = previous + chunk
        guard request.range(of: Data("\r\n\r\n".utf8)) != nil else {
          if done { connection.cancel() } else { self.receive(connection, request) }
          return
        }
        await self.respond(connection, request)
      }
    }
  }

  private func respond(_ connection: NWConnection, _ request: Data) async {
    let fields = String(data: request.prefix(1024), encoding: .utf8)?.split(separator: " ") ?? []
    guard fields.count >= 3, fields[0] == "GET" || fields[0] == "HEAD",
      fields[1].hasPrefix(prefix)
    else {
      connection.cancel()
      return
    }
    let name = String(fields[1].dropFirst(prefix.count))
    let data: Data
    let type: String
    if name == "index.m3u8" {
      data = playlist
      type = "application/vnd.apple.mpegurl"
    } else {
      guard name == "init.mp4" || window.parts.contains(where: { $0.name == name }) else {
        connection.cancel()
        return
      }
      guard let part = try? await fetch(name) else {
        connection.cancel()
        return
      }
      data = part
      type = name.hasSuffix(".ts") ? "video/mp2t" : "video/mp4"
    }
    let header =
      "HTTP/1.1 200 OK\r\nContent-Type: \(type)\r\n"
      + "Content-Length: \(data.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    var response = Data(header.utf8)
    if fields[0] == "GET" { response.append(data) }
    connection.send(content: response, completion: .contentProcessed { _ in connection.cancel() })
  }
}
