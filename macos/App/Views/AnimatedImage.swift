//  WebP animations of the logo.

import ImageIO
import SwiftUI

/// The logo draws itself once at launch, then stays still.
struct Logo: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isDrawn = false

    var body: some View {
        Group {
            if isDrawn || reduceMotion {
                Image(.logo).resizable()
            } else {
                AnimatedImage(name: scheme == .dark ? "logo-sombre" : "logo-clair", loops: false) { isDrawn = true }
            }
        }
        .aspectRatio(684.23 / 116.46, contentMode: .fit)
        .accessibilityElement()
        .accessibilityLabel("NetPick")
    }
}

struct LoadingAnimation: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if reduceMotion {
            Image(systemName: "hourglass").foregroundStyle(.secondary)
        } else {
            AnimatedImage(name: scheme == .dark ? "chargement-sombre" : "chargement-clair", loops: true)
        }
    }
}

private struct AnimatedImage: NSViewRepresentable {
    var name: String
    var loops: Bool
    var onEnd: () -> Void = {}

    func makeNSView(context: Context) -> Player { Player() }

    func updateNSView(_ view: Player, context: Context) {
        if view.name != name { view.play(name, loops: loops, onEnd: onEnd) }
    }

    final class Player: NSView, CAAnimationDelegate {
        private(set) var name = ""
        private var onEnd: () -> Void = {}

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            layer?.contentsGravity = .resizeAspect
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        func play(_ name: String, loops: Bool, onEnd: @escaping () -> Void) {
            (self.name, self.onEnd) = (name, onEnd)
            guard let animation = Self.load(name) else { return onEnd() }
            animation.repeatCount = loops ? .infinity : 1
            animation.delegate = self
            // Image shown once the animation has ended.
            layer?.contents = animation.values?.last
            layer?.add(animation, forKey: "frames")
        }

        nonisolated func animationDidStop(_ animation: CAAnimation, finished: Bool) {
            // `finished` is false when the view goes away or changes animation.
            if finished { MainActor.assumeIsolated { onEnd() } }
        }

        private static func load(_ name: String) -> CAKeyframeAnimation? {
            guard let url = Bundle.main.url(forResource: name, withExtension: "webp"),
                let source = CGImageSourceCreateWithURL(url as CFURL, nil)
            else { return nil }
            var frames: [CGImage] = []
            var starts = [0.0]
            for index in 0..<CGImageSourceGetCount(source) {
                guard let frame = CGImageSourceCreateImageAtIndex(source, index, nil) else { continue }
                let properties = CGImageSourceCopyPropertiesAtIndex(source, index, nil) as? [CFString: Any]
                let webp = properties?[kCGImagePropertyWebPDictionary] as? [CFString: Any]
                let delay = webp?[kCGImagePropertyWebPUnclampedDelayTime] as? Double ?? 0.06
                frames.append(frame)
                starts.append(starts.last! + delay)
            }
            guard let duration = starts.last, duration > 0 else { return nil }
            let animation = CAKeyframeAnimation(keyPath: "contents")
            animation.calculationMode = .discrete
            animation.values = frames
            animation.keyTimes = starts.map { NSNumber(value: $0 / duration) }
            animation.duration = duration
            return animation
        }
    }
}
