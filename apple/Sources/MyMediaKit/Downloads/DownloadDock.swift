#if os(macOS)
  import AppKit
  import SwiftData

  private final class DownloadTile: NSView {
    var percent = -1
    override func draw(_ dirtyRect: NSRect) {
      NSApp.applicationIconImage.draw(in: bounds)
      guard percent >= 0 else { return }
      let track = NSRect(
        x: bounds.width * 0.11, y: bounds.height * 0.1,
        width: bounds.width * 0.78, height: bounds.height * 0.09)
      NSColor.black.withAlphaComponent(0.82).setFill()
      NSBezierPath(roundedRect: track, xRadius: 6, yRadius: 6).fill()
      var fill = track.insetBy(dx: 2, dy: 2)
      fill.size.width *= CGFloat(percent) / 100
      NSColor.systemMint.setFill()
      NSBezierPath(roundedRect: fill, xRadius: 4, yRadius: 4).fill()
    }
  }

  extension DownloadStore {
    func updateDock(_ row: OfflineCopy? = nil) {
      guard self === Self.shared, let app = NSApp else { return }
      let dock = app.dockTile
      if let row {
        guard let tile = dock.contentView as? DownloadTile, row.size > 0 else { return }
        let percent = Int(Double(row.received) / Double(row.size) * 100)
        guard tile.percent != percent else { return }
        tile.percent = percent
      } else {
        let query = FetchDescriptor<OfflineCopy>(predicate: #Predicate { $0.queued == true })
        let count = (try? context.fetchCount(query)) ?? 0
        dock.badgeLabel = count > 0 ? String(count) : nil
        if count == 0 {
          dock.contentView = nil
        } else if dock.contentView == nil {
          dock.contentView = DownloadTile(frame: NSRect(origin: .zero, size: dock.size))
        } else if active == nil {
          (dock.contentView as? DownloadTile)?.percent = -1
        }
      }
      dock.display()
    }
  }
#endif
