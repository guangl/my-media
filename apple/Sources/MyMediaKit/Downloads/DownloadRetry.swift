import Foundation
import MediaTransferCore
import MyMediaTransport

extension DownloadStore {
  static func transient(_ error: Error) -> Bool {
    if MediaTransfer.transient(error) { return true }
    guard let rpc = error as? ConnectError else { return false }
    if let cause = rpc.exception as? URLError { return MediaTransfer.transient(cause) }
    return [.unavailable, .deadlineExceeded].contains(rpc.code)
  }
}
