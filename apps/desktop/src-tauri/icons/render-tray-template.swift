// Renders tray-template.svg to tray-template.png (36 by 36 px) with AppKit's SVG support.
// Run from the repository root: swift apps/desktop/src-tauri/icons/render-tray-template.swift
import AppKit

let dir = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent()
let side = 36
guard let svg = NSImage(contentsOf: dir.appendingPathComponent("tray-template.svg")),
  let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)
else { fatalError("could not read tray-template.svg") }
rep.size = NSSize(width: side, height: side)
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
svg.draw(in: NSRect(x: 0, y: 0, width: side, height: side))
NSGraphicsContext.restoreGraphicsState()
guard let png = rep.representation(using: .png, properties: [:]) else { fatalError("no PNG") }
try png.write(to: dir.appendingPathComponent("tray-template.png"))
