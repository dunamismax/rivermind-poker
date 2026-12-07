import RiverMindKit
import SwiftUI

/// “Start a table” (`NlLobby.svelte`'s form): seats, bots (or per-seat bot mix on private tables),
/// private or listed, blinds, stack depth (`40–100 BB` / `40–200 BB`), optional cash ante,
/// buy-in, and private home-game clocks & opt-in house rules (P13.3, P14.1, D-41).
struct NewTableView: View {
    @Bindable var model: LobbyModel
    let table: TableConnection
    let config: ConfigResponse

    private var offered: [BotOption] { LobbyWords.bots(config.bots, for: model.form.seats) }
    private var affordable: [Int] { model.form.affordable(balance: model.balance) }
    private var depthOptions: [Int] {
        model.form.isPrivate ? NewTableForm.privateDepthOptions : NewTableForm.publicDepthOptions
    }
    private var antePresets: [Int] {
        NewTableForm.antePresets(bigBlind: model.form.effectiveBigBlind)
    }

    var body: some View {
        Form {
            Section("Seats") {
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 4), spacing: 8) {
                    ForEach(config.seatCounts, id: \.self) { count in
                        Button(String(count)) { model.form.seats = count }
                            .buttonStyle(.kit(chosen: model.form.seats == count, wide: true))
                            .accessibilityIdentifier("newTable.seats.\(count)")
                            .accessibilityAddTraits(model.form.seats == count ? .isSelected : [])
                    }
                }
                .padding(.vertical, 4)
            }
            Section {
                ForEach(offered) { bot in
                    opponent(
                        kind: bot.kind, name: bot.label, note: LobbyWords.botNote(bot),
                        avatar: Faces.avatar(kind: .bot, bot: bot.kind, name: ""))
                }
                opponent(
                    kind: NewTableForm.noBots, name: "No bots", note: "Seats wait for people.",
                    avatar: Faces.avatar(kind: .human, bot: nil, name: "You"))
            } header: {
                Text("Opponents")
            } footer: {
                Text("Bots give up their seats when people want them.")
            }
            Section {
                Toggle(isOn: $model.form.isPrivate) {
                    VStack(alignment: .leading) {
                        Text("Private table")
                        Text("Not listed; share its invite link.")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                    }
                }
                .accessibilityIdentifier("newTable.private")
            }
            Section("Stakes & stack depth") {
                if model.form.isPrivate {
                    Toggle("Custom blinds", isOn: $model.form.useCustomBlinds)
                        .accessibilityIdentifier("newTable.customBlinds")
                }
                if model.form.isPrivate && model.form.useCustomBlinds {
                    HStack {
                        Text("Small blind")
                        Spacer()
                        TextField("SB", value: $model.form.customSmallBlind, format: .number.grouping(.never))
                            .keyboardType(.numberPad)
                            .multilineTextAlignment(.trailing)
                            .frame(width: 90)
                            .accessibilityIdentifier("newTable.customSB")
                    }
                    HStack {
                        Text("Big blind")
                        Spacer()
                        TextField("BB", value: $model.form.customBigBlind, format: .number.grouping(.never))
                            .keyboardType(.numberPad)
                            .multilineTextAlignment(.trailing)
                            .frame(width: 90)
                            .accessibilityIdentifier("newTable.customBB")
                    }
                } else {
                    Picker("Blinds", selection: $model.form.bigBlind) {
                        ForEach(config.stakes, id: \.bigBlind) { Text(ConfigResponse.blinds($0)).tag($0.bigBlind) }
                    }
                    .accessibilityIdentifier("newTable.blinds")
                }
                Picker("Stack depth", selection: $model.form.maxBuyInBB) {
                    ForEach(depthOptions, id: \.self) { depth in
                        Text(depth == 200 ? "40–200 BB (Deep)" : "40–\(depth) BB").tag(depth)
                    }
                }
                .accessibilityIdentifier("newTable.depth")
                Picker("Ante", selection: $model.form.ante) {
                    ForEach(antePresets, id: \.self) { ante in
                        Text(ante == 0 ? "None" : "\(ConfigResponse.chips(ante)) chips").tag(ante)
                    }
                }
                .accessibilityIdentifier("newTable.ante")
                Picker("Buy-in", selection: $model.form.buyInBlinds) {
                    ForEach(model.form.buyInChoices, id: \.self) { blinds in
                        Text(LobbyWords.buyInLabel(blinds, bigBlind: model.form.effectiveBigBlind))
                            .tag(blinds)
                            .selectionDisabled(!affordable.contains(blinds))
                    }
                }
                .accessibilityIdentifier("newTable.buyIn")
                if affordable.isEmpty {
                    Text("Not enough play chips for these blinds. Pick lower blinds, or come back tomorrow for a top-up.")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.mist.text)
                        .accessibilityIdentifier("newTable.short")
                }
            }
            if model.form.isPrivate {
                privateSetupSection
                privateHouseRulesSection
            }
            if let error = model.error {
                Section {
                    Text(error)
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("newTable.error")
                }
            }
            Section {
                Button {
                    Task { await model.newTable(config, on: table) }
                } label: {
                    Text(model.busy == .newTable ? "Dealing…" : "Sit down")
                        .kitFont(Metrics.textL)
                }
                .buttonStyle(.kit(.amber, wide: true))
                .disabled(model.busy != nil || affordable.isEmpty)
                .accessibilityIdentifier("newTable.start")
                .listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .navigationTitle("Start a table")
        .navigationBarTitleDisplayMode(.inline)
        .kitPage()
        // The page's rules: a bot that does not play the size gives way to RiverMind Easy,
        // and a buy-in the wallet does not cover gives way to the largest it does.
        .onChange(of: model.form) { _, form in
            let kept = form.normalized(config: config, balance: model.balance)
            if kept != form { model.form = kept }
        }
    }

    @ViewBuilder private var privateSetupSection: some View {
        Section {
            TextField("Custom table name (optional)", text: $model.form.customName)
                .accessibilityIdentifier("newTable.customName")
            Picker("Action clock", selection: $model.form.actionSeconds) {
                ForEach(NewTableForm.actionClockOptions, id: \.self) { secs in
                    Text("\(secs) s").tag(secs)
                }
            }
            .accessibilityIdentifier("newTable.actionSeconds")
            Picker("Time bank", selection: $model.form.timeBankSeconds) {
                ForEach(NewTableForm.timeBankOptions, id: \.self) { secs in
                    Text(secs == 0 ? "Off (0 s)" : "\(secs) s").tag(secs)
                }
            }
            .accessibilityIdentifier("newTable.timeBankSeconds")
            Toggle("Customize bot per seat", isOn: $model.form.useSeatMix)
                .accessibilityIdentifier("newTable.useSeatMix")
            if model.form.useSeatMix {
                LabeledContent("Seat 1", value: "You (Host)")
                ForEach(1..<model.form.seats, id: \.self) { seatIndex in
                    Picker("Seat \(seatIndex + 1)", selection: seatBotBinding(seatIndex)) {
                        Text("Open").tag(String?.none)
                        ForEach(offered) { bot in
                            Text(bot.label).tag(String?.some(bot.kind))
                        }
                    }
                    .accessibilityIdentifier("newTable.seatBot.\(seatIndex)")
                }
            }
        } header: {
            Text("Home-game setup")
        } footer: {
            Text("Custom names, clocks, and per-seat bot mixes apply to private tables only.")
        }
    }

    @ViewBuilder private var privateHouseRulesSection: some View {
        Section {
            Toggle(isOn: $model.form.allowRunItTwice) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Run It Twice")
                    Text("Unanimous all-in consent deals two independent boards.")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.mist.text)
                }
            }
            .accessibilityIdentifier("newTable.runItTwice")
            Toggle(isOn: $model.form.allowRabbitHunt) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Rabbit Hunting")
                    Text("Reveal the next street after an uncontested pre-river fold.")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.mist.text)
                }
            }
            .accessibilityIdentifier("newTable.rabbitHunt")
        } header: {
            Text("Private house rules")
        } footer: {
            Text("Strictly opt-in for private tables only — never enabled on public tables, tournaments, or leaderboards.")
        }
    }

    private func seatBotBinding(_ index: Int) -> Binding<String?> {
        Binding(
            get: {
                guard index < model.form.seatBots.count else {
                    return model.form.bots == NewTableForm.noBots ? nil : model.form.bots
                }
                return model.form.seatBots[index]
            },
            set: { next in
                var mix = model.form.seatBots
                while mix.count < model.form.seats {
                    mix.append(model.form.bots == NewTableForm.noBots ? nil : model.form.bots)
                }
                if !mix.isEmpty { mix[0] = nil }
                if index > 0 && index < mix.count { mix[index] = next }
                model.form.seatBots = mix
            })
    }

    private func opponent(kind: String, name: String, note: String, avatar: String) -> some View {
        let chosen = model.form.bots == kind
        return Button {
            model.form.bots = kind
        } label: {
            HStack(spacing: 10) {
                Avatar(name: avatar)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).foregroundStyle(chosen ? Palette.gold.color : Palette.paper.color)
                    if !note.isEmpty {
                        Text(note)
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                    }
                }
                Spacer()
                if chosen { Image(systemName: "checkmark").foregroundStyle(Palette.gold.color) }
            }
        }
        .accessibilityIdentifier("newTable.bot.\(kind)")
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}
