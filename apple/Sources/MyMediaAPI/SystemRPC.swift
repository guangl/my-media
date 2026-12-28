import MyMediaTransport

package struct SystemRPC: Sendable {
  private let transport: ConnectTransport
  private static let service = "mymedia.v1.SystemService/"

  package init(_ address: String) throws {
    transport = try ConnectTransport(address)
  }

  package func watchTasks(_ yield: (Mymedia_V1_WatchTasksResponse) -> Void) async throws {
    try await transport.stream(Self.service + "WatchTasks", yield)
  }

  package func libraryChanges(request: Mymedia_V1_LibraryChangesRequest, headers: Headers = [:])
    async throws -> Mymedia_V1_LibraryChangesResponse
  { try await transport.invoke(Self.service + "LibraryChanges", request, headers: headers) }
  package func shelf(request: Mymedia_V1_ShelfRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_ShelfResponse
  { try await transport.invoke(Self.service + "Shelf", request, headers: headers) }
  package func playback(request: Mymedia_V1_PlaybackRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_PlaybackResponse
  { try await transport.invoke(Self.service + "Playback", request, headers: headers, timeout: 600) }
  package func watchState(request: Mymedia_V1_WatchStateRequest, headers: Headers = [:])
    async throws
    -> Mymedia_V1_WatchStateResponse
  {
    try await transport.invoke(
      Self.service + "WatchState", request, headers: headers, shared: request.action == "resume")
  }
  package func catalog(
    request: Mymedia_V1_CatalogRequest, headers: Headers = [:], timeout: Double = 5
  ) async throws
    -> Mymedia_V1_CatalogResponse
  {
    try await transport.invoke(
      Self.service + "Catalog", request, headers: headers, shared: request.sort != "random",
      timeout: timeout)
  }
  package func listLibraries(request: Mymedia_V1_ListLibrariesRequest, headers: Headers = [:])
    async throws
    -> Mymedia_V1_ListLibrariesResponse
  {
    try await transport.invoke(
      Self.service + "ListLibraries", request, headers: headers, shared: true)
  }
  package func listTasks(request: Mymedia_V1_ListTasksRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_ListTasksResponse
  {
    try await transport.invoke(Self.service + "ListTasks", request, headers: headers, shared: true)
  }
  package func getStatus(request: Mymedia_V1_GetStatusRequest, headers: Headers = [:]) async throws
    -> Mymedia_V1_GetStatusResponse
  {
    try await transport.invoke(Self.service + "GetStatus", request, headers: headers, shared: true)
  }
  package func manageTask(request: Mymedia_V1_ManageTaskRequest) async throws
    -> Mymedia_V1_ManageTaskResponse
  { try await transport.invoke(Self.service + "ManageTask", request, headers: [:]) }
}
