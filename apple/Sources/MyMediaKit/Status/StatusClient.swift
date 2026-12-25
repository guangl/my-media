import Foundation
import MyMediaAPI

public enum StatusClient {
  public static func fetch(_ address: String) async throws -> ServiceStatus {
    let data = try await SystemRPC(address).getStatus(request: .init())
    return ServiceStatus(data)
  }
  public static func tasks(_ address: String, id: String = "") async throws -> [ScanTask] {
    var req = Mymedia_V1_ListTasksRequest()
    req.id = id
    return try await SystemRPC(address).listTasks(request: req).tasks.map(ScanTask.init)
  }
  public static func watch(_ address: String) throws -> AsyncThrowingStream<[ScanTask], Error> {
    let service = try SystemRPC(address)
    return AsyncThrowingStream(bufferingPolicy: .bufferingNewest(1)) { sink in
      let worker = Task {
        do {
          try await service.watchTasks { snapshot in
            sink.yield(snapshot.tasks.map(ScanTask.init))
          }
          sink.finish()
        } catch { sink.finish(throwing: error) }
      }
      sink.onTermination = { _ in worker.cancel() }
    }
  }
}

#if os(macOS)
  struct MacRelease: Decodable {
    let state: String
    let tag: String?
    func message(installed: String) -> String {
      if state == "disabled" { return "服务器未开启版本检查，可在发布页手动查看。" }
      guard ["available", "current"].contains(state), let tag else { return "暂时无法获取版本信息。" }
      let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
      return version.compare(installed, options: .numeric) == .orderedDescending
        ? "发现新版本 \(tag)" : "当前版本已是最新或更高版本。"
    }
  }

  extension StatusClient {
    static func release(_ address: String) async throws -> MacRelease {
      guard let url = URL(string: address)?.appending(path: "manage/release") else {
        throw URLError(.badURL)
      }
      let (data, response) = try await URLSession.shared.data(
        for: URLRequest(url: url, timeoutInterval: 6))
      guard (response as? HTTPURLResponse)?.statusCode == 200 else {
        throw URLError(.badServerResponse)
      }
      return try JSONDecoder().decode(MacRelease.self, from: data)
    }
  }
#endif
