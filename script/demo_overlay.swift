// Render original geometric demonstration media, never read user images.
import AppKit
import ImageIO
import UniformTypeIdentifiers
let output = CommandLine.arguments[1]
for (index, label) in ["CUT", "JOIN", "CREATE"].enumerated() {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1920, pixelsHigh: 1080, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = context
    NSColor.white.withAlphaComponent(0.2).setStroke()
    let frame = NSBezierPath(rect: NSRect(x: 120, y: 120, width: 1680, height: 840)); frame.lineWidth = 2; frame.stroke()
    func text(_ value: String, _ size: CGFloat, _ x: CGFloat, _ y: CGFloat, _ opacity: CGFloat = 1) {
        (value as NSString).draw(at: NSPoint(x: x, y: y), withAttributes: [.font: NSFont.systemFont(ofSize: size, weight: .semibold), .foregroundColor: NSColor.white.withAlphaComponent(opacity)])
    }
    text("OPENJOINCUT", 34, 180, 850, 0.8)
    text(label, 160, 170, 430)
    text("CLIP 0\(index+1)  /  SYNTHETIC DEMO", 28, 180, 190, 0.8)
    NSGraphicsContext.restoreGraphicsState()
    try bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: output).appendingPathComponent("overlay-\(index+1).png"))
}
