import SwiftUI

private let presets = [
    ("Every 30 minutes", "30m"), ("Hourly", "1h"), ("Daily at 9", "daily@09:00"), ("Weekdays at 9", "weekdays@09:00"), ("Mondays at 9", "mon@09:00"),
]

private func moment(_ at: Double) -> String {
    let then = Date(timeIntervalSince1970: at / 1000), calendar = Calendar.current
    let time = then.formatted(date: .omitted, time: .shortened)
    if calendar.isDateInToday(then) { return "today at \(time)" }
    if calendar.isDateInTomorrow(then) { return "tomorrow at \(time)" }
    if calendar.isDateInYesterday(then) { return "yesterday at \(time)" }
    return then.formatted(.dateTime.weekday().day().month()) + " at \(time)"
}

struct SchedulesPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    /// The one being written; one without an id is new.
    @State private var form: Schedule?

    var body: some View {
        if let form {
            Form(schedule: form) { self.form = nil }
        } else {
            VStack(spacing: 0) {
                PageHead(title: "Schedules", onBack: nav.leave) { if !store.schedules.isEmpty { RoundButton("plus", "New schedule", size: 44, color: .ink, onTap: new) } }
                if store.schedules.isEmpty && !store.connected {
                    VStack(spacing: 4) {
                        Text("Cannot reach your computer").type(17, .ink, .medium)
                        Text("Is it awake and online?").type(15, .muted).multilineTextAlignment(.center)
                        Pill("Try again", height: 36) { store.wake() }.padding(.top, 6)
                    }.padding(36).frame(maxHeight: .infinity)
                } else if store.schedules.isEmpty {
                    VStack(spacing: 5) {
                        Icon("clock", 27, .soft).frame(width: 60, height: 60).lit(.button, 19).padding(.bottom, 13)
                        Text("Let an agent work on its own").type(17, .ink, .medium)
                        Text("A summary of last night's changes every morning, or a check that runs every hour.").type(15, .muted).multilineTextAlignment(.center).padding(.bottom, 15)
                        Pill("New schedule", primary: true, onTap: new)
                    }.padding(36).frame(maxHeight: .infinity)
                } else {
                    ScrollView { VStack(spacing: 10) { ForEach(store.schedules) { row($0) } }.padding(.horizontal, 16).column() }
                }
            }
        }
    }

    private func new() { form = Schedule(cwd: store.meta.folder.isEmpty ? store.defaultCwd : store.meta.folder) }

    private func row(_ schedule: Schedule) -> some View {
        Card {
            HStack {
                VStack(alignment: .leading, spacing: 1) {
                    Text(schedule.name).type(16, schedule.enabled ? .ink : .muted, .medium).lineLimit(1)
                    let next = schedule.enabled ? schedule.nextRunAt.map { "next \(moment($0))" } : nil
                    Text([schedule.cadenceLabel, next].compactMap { $0 }.joined(separator: " · ")).type(13.5, .muted)
                }.frame(maxWidth: .infinity, alignment: .leading).tap { form = schedule }
                Toggle(schedule.name, isOn: Binding { schedule.enabled } set: { on in
                    var next = schedule
                    next.enabled = on
                    save(store, next)
                }).labelsHidden().tint(.accent)
            }.padding(EdgeInsets(top: 13, leading: 16, bottom: 0, trailing: 12))
            HStack(spacing: 0) {
                Text("Run now").type(14, .accent).padding(8).tap { store.request("run_schedule", ["scheduleId": schedule.id]) }
                if let last = schedule.lastRunAt, let sid = schedule.lastSid {
                    let failed = schedule.lastStatus != nil && schedule.lastStatus != "ok"
                    Text("\(failed ? "Failed" : "Ran") \(moment(last))").type(14, failed ? .removed : .muted).lineLimit(1).padding(8).tap {
                        store.open(sid)
                        nav.leave()
                        nav.showSidebar(false)
                    }
                }
                // The rest of the card opens the editor too, as on the other apps.
                Spacer(minLength: 8).frame(height: 36).contentShape(Rectangle()).tap { form = schedule }
            }.padding(EdgeInsets(top: 0, leading: 8, bottom: 6, trailing: 12))
        }
    }
}

private func save(_ store: Store, _ schedule: Schedule) {
    var fields: [String: Any] = ["name": schedule.name, "prompt": schedule.prompt, "cadence": schedule.cron, "enabled": schedule.enabled]
    if !schedule.id.isEmpty { fields["id"] = schedule.id }
    fields["cwd"] = schedule.cwd
    store.request("save_schedule", ["schedule": fields])
}

private struct Form: View {
    @Environment(Store.self) private var store
    @State var schedule: Schedule
    let onDone: () -> Void
    @State private var sure = false

    var body: some View {
        let isNew = schedule.id.isEmpty
        VStack(spacing: 0) {
            PageHead(title: isNew ? "New schedule" : "Schedule", onBack: onDone) {
                Pill("Save", primary: true, enabled: ![schedule.name, schedule.prompt, schedule.cron].contains { $0.allSatisfy(\.isWhitespace) }, height: 38) {
                    var done = schedule
                    done.name = done.name.trimmingCharacters(in: .whitespacesAndNewlines)
                    done.prompt = done.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                    done.cron = done.cron.trimmingCharacters(in: .whitespacesAndNewlines)
                    save(store, done)
                    onDone()
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    label("Name")
                    Field(value: $schedule.name, hint: "Morning check")
                    label("What should the agent do?")
                    Field(value: $schedule.prompt, hint: "Every run starts a new chat with this", single: false)
                    label("When")
                    chips(presets.map(\.0), presets.firstIndex { $0.1 == schedule.cron }) { schedule.cron = presets[$0].1 }
                    Field(value: $schedule.cron, hint: "daily@09:00, 2h, or cron").textInputAutocapitalization(.never).autocorrectionDisabled()
                    label("Where")
                    chips(folders.map(projectName), folders.firstIndex(of: schedule.cwd ?? "")) { schedule.cwd = folders[$0] }
                    if !isNew {
                        Pill(sure ? "Tap again to delete" : "Delete") {
                            if sure { store.request("delete_schedule", ["scheduleId": schedule.id]); onDone() }
                            sure = true
                        }.padding(.vertical, 18)
                    }
                }.padding(.horizontal, 16).column()
            }.scrollDismissesKeyboard(.interactively)
        }
    }

    private var folders: [String] {
        var seen: Set<String> = []
        return Array(([schedule.cwd ?? store.defaultCwd] + store.sessions.map(\.folder)).filter { !$0.contains("/.") && seen.insert($0).inserted }.prefix(8))
    }

    private func label(_ text: String) -> some View { Text(text).type(14, .muted, .medium).padding(.leading, 4).padding(.top, 12) }

    private func chips(_ names: [String], _ chosen: Int?, _ onChoose: @escaping (Int) -> Void) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 7) {
                ForEach(names.indices, id: \.self) { ix in
                    Text(names[ix]).type(14, ix == chosen ? .white : .soft).padding(.horizontal, 14).frame(height: 44)
                        .background { if ix == chosen { Color.clear.lit(Color.accent, 18) } else { Pane(lit: .button, corner: 18) } }.tap { onChoose(ix) }
                }
            }
        }
    }
}
