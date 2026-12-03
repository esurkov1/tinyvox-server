// Draws the README images: docs/icon.png (the TinyVox squircle with a server rack whose top unit carries the voice
// waveform) and docs/request.png (a request and its answer, on the same backdrop as the macOS app's README).
// Run from the project root: swift scripts/art.swift
import AppKit

func render(_ w: Int, _ h: Int, _ body: (CGFloat) -> Void) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    body(1)
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

func pill(_ r: NSRect, _ radius: CGFloat) -> NSBezierPath { NSBezierPath(roundedRect: r, xRadius: radius, yRadius: radius) }

// Icon, on Apple's 1024 grid scaled to px.
func icon(_ px: Int) -> Data {
    render(px, px) { _ in
        let s = CGFloat(px) / 1024
        let body = NSRect(x: 100 * s, y: 100 * s, width: 824 * s, height: 824 * s)
        let shape = pill(body, 185 * s)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor(white: 0, alpha: 0.35)
        shadow.shadowBlurRadius = 24 * s
        shadow.shadowOffset = NSSize(width: 0, height: -10 * s)
        shadow.set()
        NSColor.black.setFill()
        shape.fill()
        NSGraphicsContext.restoreGraphicsState()

        NSGraphicsContext.saveGraphicsState()
        shape.addClip()
        NSGradient(colors: [NSColor(white: 0.20, alpha: 1), NSColor(white: 0.04, alpha: 1)])!.draw(in: body, angle: -90)
        NSGradient(colors: [NSColor(white: 1, alpha: 0.09), NSColor(white: 1, alpha: 0)])!
            .draw(in: NSRect(x: body.minX, y: body.midY, width: body.width, height: body.height / 2), angle: -90)

        // Rack: three units, the top one tall with the waveform, two slim ones below; each with a status light.
        let x0: CGFloat = 250, width: CGFloat = 524
        let units: [(y: CGFloat, h: CGFloat)] = [(477, 270), (377, 76), (277, 76)]
        let green = NSColor(calibratedRed: 0.30, green: 0.92, blue: 0.52, alpha: 1)
        for (i, u) in units.enumerated() {
            let r = NSRect(x: x0 * s, y: u.y * s, width: width * s, height: u.h * s)
            let unit = pill(r, 34 * s)
            NSGradient(colors: [NSColor(white: 0.17, alpha: 1), NSColor(white: 0.10, alpha: 1)])!.draw(in: unit, angle: -90)
            unit.lineWidth = 3 * s
            NSColor(white: 1, alpha: 0.13).setStroke()
            unit.stroke()
            // status light
            let d: CGFloat = 22
            let led = NSRect(x: (x0 + width - 38 - d) * s, y: (u.y + u.h / 2 - d / 2) * s, width: d * s, height: d * s)
            NSGraphicsContext.saveGraphicsState()
            let glow = NSShadow()
            glow.shadowColor = green.withAlphaComponent(0.8)
            glow.shadowBlurRadius = 18 * s
            glow.shadowOffset = .zero
            glow.set()
            (i == 0 ? green : green.withAlphaComponent(0.55)).setFill()
            NSBezierPath(ovalIn: led).fill()
            NSGraphicsContext.restoreGraphicsState()
            if i > 0 { // vents
                for k in 0..<5 {
                    let v = NSRect(x: (x0 + 44 + CGFloat(k) * 34) * s, y: (u.y + u.h / 2 - 15) * s, width: 12 * s, height: 30 * s)
                    NSColor(white: 1, alpha: 0.16).setFill()
                    pill(v, 6 * s).fill()
                }
            }
        }
        // Waveform in the top unit.
        let heights: [CGFloat] = [0.30, 0.58, 0.82, 1.0, 0.70, 0.48, 0.26]
        let barW: CGFloat = 30, gap: CGFloat = 24, maxH: CGFloat = 190
        let total = CGFloat(heights.count) * barW + CGFloat(heights.count - 1) * gap
        let cx: CGFloat = x0 + (width - 60) / 2, cy: CGFloat = 477 + 135
        let glow = NSShadow()
        glow.shadowColor = NSColor(white: 1, alpha: 0.25)
        glow.shadowBlurRadius = 28 * s
        glow.shadowOffset = .zero
        for (i, k) in heights.enumerated() {
            let h = maxH * k
            let r = NSRect(x: (cx - total / 2 + CGFloat(i) * (barW + gap)) * s, y: (cy - h / 2) * s, width: barW * s, height: h * s)
            let bar = pill(r, barW / 2 * s)
            NSGraphicsContext.saveGraphicsState()
            glow.set()
            NSColor.white.setFill()
            bar.fill()
            NSGraphicsContext.restoreGraphicsState()
            NSGradient(colors: [NSColor(white: 1, alpha: 1), NSColor(white: 0.86, alpha: 1)])!.draw(in: bar, angle: -90)
        }
        NSGraphicsContext.restoreGraphicsState()

        let edge = pill(body.insetBy(dx: 1 * s, dy: 1 * s), 184 * s)
        edge.lineWidth = 2 * s
        NSColor(white: 1, alpha: 0.12).setStroke()
        edge.stroke()
    }
}

// Banner: a request and its JSON answer in a black panel over the macOS app README's gradient.
func banner() -> Data {
    let W: CGFloat = 1520, H: CGFloat = 300
    return render(Int(W), Int(H)) { _ in
        let rgb = { (r: CGFloat, g: CGFloat, b: CGFloat) in NSColor(calibratedRed: r / 255, green: g / 255, blue: b / 255, alpha: 1) }
        NSGradient(colors: [rgb(52, 56, 104), rgb(108, 78, 140), rgb(150, 104, 140), rgb(214, 134, 118)])!
            .draw(in: NSRect(x: 0, y: 0, width: W, height: H), angle: -18)

        let panel = NSRect(x: 150, y: 50, width: W - 300, height: H - 100)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor(white: 0, alpha: 0.45)
        shadow.shadowBlurRadius = 40
        shadow.shadowOffset = NSSize(width: 0, height: -12)
        shadow.set()
        NSColor.black.setFill()
        pill(panel, 38).fill()
        NSGraphicsContext.restoreGraphicsState()

        // Waveform mark, as on the island.
        let heights: [CGFloat] = [0.4, 0.75, 1.0, 0.65, 0.35]
        for (i, k) in heights.enumerated() {
            let h = 30 * k
            NSColor.white.setFill()
            pill(NSRect(x: panel.minX + 44 + CGFloat(i) * 11, y: panel.maxY - 51 - h / 2, width: 5, height: h), 2.5).fill()
        }

        let mono = NSFont(name: "SFMono-Regular", size: 25) ?? NSFont.monospacedSystemFont(ofSize: 25, weight: .regular)
        let monoBold = NSFont(name: "SFMono-Semibold", size: 25) ?? NSFont.monospacedSystemFont(ofSize: 25, weight: .semibold)
        let white = NSColor.white, gray = NSColor(white: 1, alpha: 0.45), dim = NSColor(white: 1, alpha: 0.30)
        func line(_ parts: [(String, NSFont, NSColor)], _ x: CGFloat, _ y: CGFloat) {
            let s = NSMutableAttributedString()
            for (t, f, c) in parts { s.append(NSAttributedString(string: t, attributes: [.font: f, .foregroundColor: c])) }
            s.draw(at: NSPoint(x: x, y: y))
        }
        let x = panel.minX + 120
        line([("$ ", mono, dim), ("curl --data-binary @voice.ogg ", mono, white), ("\"server:8080/transcribe?lang=en\"", mono, gray)],
             x, panel.maxY - 66)
        line([("{", mono, gray), ("\"text\"", mono, gray), (": ", mono, gray),
              ("\"Your words come back as text\"", monoBold, white), (",", mono, gray)], x, panel.maxY - 122)
        line([(" \"lang\"", mono, gray), (": ", mono, gray), ("\"en\"", mono, white), (", ", mono, gray),
              ("\"model\"", mono, gray), (": ", mono, gray), ("\"en-ru-uk\"", mono, white), (", ", mono, gray),
              ("\"duration_s\"", mono, gray), (": ", mono, gray), ("2.9", mono, white), (", ", mono, gray),
              ("\"rtf\"", mono, gray), (": ", mono, gray), ("0.04", mono, white), ("}", mono, gray)], x, panel.maxY - 164)
    }
}

try! FileManager.default.createDirectory(atPath: "docs", withIntermediateDirectories: true)
try! icon(256).write(to: URL(fileURLWithPath: "docs/icon.png"))
try! banner().write(to: URL(fileURLWithPath: "docs/request.png"))
print("docs/icon.png, docs/request.png")
