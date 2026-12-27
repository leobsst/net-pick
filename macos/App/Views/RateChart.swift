import Charts
import SwiftUI

enum ChartRange: Int, CaseIterable, Identifiable {
    case minute = 60
    case fiveMinutes = 300
    case quarterHour = 900

    var id: Self { self }
    var title: String { "\(rawValue / 60) min" }
    /// Seconds between two tick marks.
    var tick: Int { self == .minute ? 15 : rawValue / 5 }
}

struct ChartRangePicker: View {
    @Environment(Store.self) private var store

    var body: some View {
        @Bindable var store = store
        Picker("Period", selection: $store.chartRange) {
            ForEach(ChartRange.allCases) { Text($0.title) }
        }
        .pickerStyle(.segmented)
        .help("Time span shown by the charts")
    }
}

/// Rate curves, with a legend and values on hover.
struct RateChart: View {
    struct Series: Identifiable {
        var id: String
        var label: String
        var color: Color
        /// One value per second, the latest at the end.
        var values: [Double]

        func value(ago seconds: Int) -> Double? {
            values.indices.contains(values.count - 1 - seconds) ? values[values.count - 1 - seconds] : nil
        }
    }

    @Environment(Store.self) private var store
    var series: [Series]
    var height: CGFloat
    /// Seconds ago, under the pointer.
    @State private var hovered: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            legend
            chart.frame(height: height)
        }
    }

    private var legend: some View {
        HStack(spacing: 18) {
            ForEach(series) { line in
                HStack(spacing: 6) {
                    Circle().fill(line.color).frame(width: 8, height: 8)
                    Text(line.label).lineLimit(1)
                    Text(line.value(ago: hovered ?? 0).map(rate) ?? "–").monospacedDigit().foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
            }
            Spacer(minLength: 0)
            Text(hovered.map { String(localized: "\(Self.duration($0)) ago") } ?? String(localized: "now")).foregroundStyle(.secondary)
        }
        .font(.callout)
    }

    private var chart: some View {
        let range = store.chartRange
        // Almost no traffic must not fill the chart.
        let top = max(peak * 1.1, 10_000)
        return Chart {
            ForEach(series) { line in
                ForEach(points(line.values), id: \.x) { point in
                    LineMark(x: .value("Time", point.x), y: .value("Speed", point.y), series: .value("Line", line.id))
                        .foregroundStyle(line.color)
                        .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                }
            }
            if let hovered {
                RuleMark(x: .value("Time", -hovered)).foregroundStyle(.secondary).lineStyle(StrokeStyle(lineWidth: 1))
            }
        }
        .chartXScale(domain: -range.rawValue...0)
        .chartYScale(domain: 0...top)
        .chartXAxis {
            AxisMarks(values: Array(stride(from: -range.rawValue, through: 0, by: range.tick))) { mark in
                AxisGridLine()
                if let seconds = mark.as(Int.self), seconds < 0, seconds > -range.rawValue {
                    AxisValueLabel { Text(verbatim: "−\(Self.duration(-seconds))") }
                }
            }
        }
        .chartYAxis {
            AxisMarks(values: Array(stride(from: 0, through: top, by: Self.step(upTo: top)))) { mark in
                AxisGridLine()
                AxisValueLabel { mark.as(Double.self).map { Text(rate($0)) } }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { geometry in
                Rectangle().fill(.clear).contentShape(.rect).onContinuousHover { phase in
                    guard case .active(let location) = phase, let plot = proxy.plotFrame,
                        let x: Double = proxy.value(atX: location.x - geometry[plot].origin.x),
                        (Double(-range.rawValue)...0).contains(x)
                    else { return hovered = nil }
                    hovered = Int((-x).rounded())
                }
            }
        }
    }

    private var peak: Double {
        series.flatMap { $0.values.suffix(store.chartRange.rawValue) }.max() ?? 0
    }

    /// 180 points at most. Averages cover slices fixed in time: the curve slides
    /// without changing shape.
    private func points(_ values: [Double]) -> [(x: Double, y: Double)] {
        let step = max(1, store.chartRange.rawValue / 180)
        let recent = Array(values.suffix(store.chartRange.rawValue))
        let slices = Dictionary(grouping: recent.indices) { (store.measures.ticks - (recent.count - 1 - $0)) / step }
        return slices.sorted { $0.key < $1.key }.map { _, slice in
            let count = Double(slice.count)
            return (
                slice.reduce(0) { $0 - Double(recent.count - 1 - $1) } / count, slice.reduce(0) { $0 + recent[$1] } / count
            )
        }
    }

    /// 1, 2 or 5 times a power of ten: labels are rounded, a step of 2.5 kB would
    /// show "2" then "5".
    private static func step(upTo top: Double) -> Double {
        let magnitude = pow(10, floor(log10(top / 4)))
        return [1, 2, 5, 10].map { $0 * magnitude }.first { top / $0 <= 4 } ?? top
    }

    private static func duration(_ seconds: Int) -> String {
        if seconds < 60 { return "\(seconds) s" }
        return seconds % 60 == 0 ? "\(seconds / 60) min" : "\(seconds / 60) min \(seconds % 60) s"
    }
}
