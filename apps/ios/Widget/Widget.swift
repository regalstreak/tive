import SwiftUI
import WidgetKit

@main
struct AgentsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "Agents", provider: Provider()) { Agents(counts: $0.counts, now: $0.date) }
            .configurationDisplayName("Agents")
            .description("How many agents need you, and how many work.")
            .supportedFamilies([.systemSmall, .systemMedium])
    }
}

struct Entry: TimelineEntry { let date: Date, counts: AgentCounts }

struct Provider: TimelineProvider {
    private var sample: AgentCounts { AgentCounts(all: ["": AgentCount(name: "", needs: 2, works: 3, at: .now)]) }

    func placeholder(in context: Context) -> Entry { Entry(date: .now, counts: sample) }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
        completion(Entry(date: .now, counts: context.isPreview ? sample : .read()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        let counts = AgentCounts.read(), midnight = Calendar.current.startOfDay(for: .now.addingTimeInterval(86_400))
        // The app says when there is something new. After midnight, a time alone would be wrong.
        completion(Timeline(entries: [Entry(date: .now, counts: counts), Entry(date: midnight, counts: counts)], policy: .never))
    }
}

/// The colours are those of `Theme.swift`.
private struct Agents: View {
    let counts: AgentCounts, now: Date
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if counts.latest != nil {
                HStack(alignment: .top, spacing: 0) {
                    count(counts.needs, counts.needs == 1 ? "needs you" : "need you", tone(0xE0A368, 0xB86E2C))
                    count(counts.works, "working", tone(0x3B93FF, 0x0A6CFF))
                }
            }
            Text(age).font(.system(size: 12)).foregroundStyle(soft).lineLimit(3).minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .containerBackground(tone(0x141416, 0xFFFFFF), for: .widget)
        .widgetURL(URL(string: "tive://agents"))
    }

    private var soft: Color { tone(0xB8B8BE, 0x48484D) }

    private func count(_ number: Int, _ word: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("\(number)").font(.system(size: 34, weight: .medium)).foregroundStyle(number > 0 ? color : tone(0x8E8E96, 0x6E6E73))
            Text(word).font(.system(size: 13)).foregroundStyle(soft).lineLimit(1).minimumScaleFactor(0.7)
        }.frame(maxWidth: .infinity, alignment: .leading).accessibilityElement(children: .combine)
    }

    private var age: String {
        guard let latest = counts.latest else { return "Open Tive to see your agents here" }
        guard let missed = counts.missed else { return "At \(time(latest))" }
        return "\(missed.name) not reached since \(time(missed.at))"
    }

    private func time(_ at: Date) -> String {
        let clock = at.formatted(date: .omitted, time: .shortened)
        return Calendar.current.isDate(at, inSameDayAs: now) ? clock : at.formatted(.dateTime.month().day()) + ", " + clock
    }

    private func tone(_ dark: Int, _ light: Int) -> Color {
        let hex = scheme == .dark ? dark : light
        return Color(red: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255, blue: Double(hex & 255) / 255)
    }
}
