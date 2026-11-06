// Encode an opaque master as RGBA PNG for Tauri without altering its appearance.
import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

guard CommandLine.arguments.count == 2 else { fatalError("Usage: prepare_icon.swift <icon.png>") }
let url = URL(fileURLWithPath: CommandLine.arguments[1])
guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil), image.width == image.height,
      let context = CGContext(data: nil, width: image.width, height: image.height,
                              bitsPerComponent: 8, bytesPerRow: image.width * 4,
                              space: CGColorSpace(name: CGColorSpace.sRGB)!,
                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
    fatalError("Expected a square PNG master")
}
context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
let pixels = context.data!.assumingMemoryBound(to: UInt8.self)
for index in stride(from: 3, to: image.width * image.height * 4, by: 4) {
    guard pixels[index] == 255 else { fatalError("The icon must be full-bleed and fully opaque") }
}
guard let encoded = context.makeImage(),
      let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
    fatalError("Unable to encode PNG")
}
CGImageDestinationAddImage(destination, encoded, nil)
guard CGImageDestinationFinalize(destination) else { fatalError("Unable to save RGBA icon") }
print("Opaque RGBA icon: \(image.width)×\(image.height)")
