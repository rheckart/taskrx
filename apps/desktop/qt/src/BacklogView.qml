import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var backlog: ({})
    property bool connected: false

    spacing: 10

    function isSet(v) {
        return v !== undefined && v !== null
    }

    Label {
        Layout.fillWidth: true
        text: "Things with no set time. Taken or Done records it now, and the item stays here."
        font.pixelSize: 12
        color: theme.textSecondary
        wrapMode: Text.Wrap
    }

    Label {
        objectName: "backlogEmpty"
        visible: (root.backlog.items || []).length === 0
        text: root.backlog.empty_text || "Nothing in the Backlog."
        font.pixelSize: 14
        color: theme.textSecondary
    }

    Repeater {
        model: (root.backlog && root.backlog.items) ? root.backlog.items.length : 0
        delegate: ColumnLayout {
            required property int index
            readonly property var entry: (root.backlog && root.backlog.items && index < root.backlog.items.length)
                                         ? root.backlog.items[index]
                                         : ({})
            Layout.fillWidth: true
            spacing: 8

            CardRow {
                Layout.fillWidth: true
                highlighted: root.isSet(entry.recently_recorded_at_ms)

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Label {
                            Layout.fillWidth: true
                            text: entry.name || ""
                            font.pixelSize: 15
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }

                        Label {
                            visible: !!entry.dosage
                            Layout.fillWidth: true
                            text: entry.dosage || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        visible: !root.isSet(entry.recently_recorded_at_ms)
                        text: entry.subtitle || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: root.connected && !entry.in_flight
                        text: entry.timing_open ? "Cancel" : "Give it a time"
                        onClicked: bridge.dispatch({
                            type: "toggle_timing",
                            reminder_id: entry.reminder_id
                        })
                    }

                    Label {
                        visible: root.connected && !!entry.in_flight
                        text: entry.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: root.connected && !entry.in_flight && root.isSet(entry.recently_recorded_at_ms)
                        primary: !!entry.confirm_again
                        text: entry.confirm_again ? "Record again?" : "Record again"
                        onClicked: bridge.dispatch({
                            type: "backlog_record",
                            reminder_id: entry.reminder_id
                        })
                    }

                    StyledButton {
                        visible: root.connected && !entry.in_flight && root.isSet(entry.recently_recorded_at_ms) && !!entry.can_undo_recent
                        text: "Undo"
                        onClicked: bridge.dispatch({
                            type: "undo_recent",
                            reminder_id: entry.reminder_id,
                            source: "backlog"
                        })
                    }

                    Label {
                        visible: root.connected && !entry.in_flight && root.isSet(entry.recently_recorded_at_ms)
                        text: entry.recently_recorded_text || ""
                        font.pixelSize: 12
                        color: theme.success
                    }

                    StyledButton {
                        visible: root.connected && !entry.in_flight && !root.isSet(entry.recently_recorded_at_ms)
                        primary: true
                        text: entry.record_label || (entry.kind === "medication" ? "Taken" : "Done")
                        onClicked: bridge.dispatch({
                            type: "backlog_record",
                            reminder_id: entry.reminder_id
                        })
                    }
                }
            }

            // Inline "Give it a time" editor
            CardRow {
                id: timingEditor
                objectName: (!!entry.timing_open && root.connected && !!root.backlog.timing) ? "timingEditor" : ""
                visible: !!entry.timing_open && root.connected && !!root.backlog.timing
                highlighted: true
                Layout.fillWidth: true

                function syncAll() {
                    const t = root.backlog ? root.backlog.timing : null
                    if (!t)
                        return
                    if (timesField.text !== (t.times || ""))
                        timesField.text = t.times || ""
                    if (daysOfMonthField.text !== (t.days_of_month || ""))
                        daysOfMonthField.text = t.days_of_month || ""
                    if (everyField.text !== (t.every || ""))
                        everyField.text = t.every || ""
                    if (dateField.text !== (t.date || ""))
                        dateField.text = t.date || ""
                    if (atField.text !== (t.at || ""))
                        atField.text = t.at || ""
                    if (gapField.text !== (t.gap || ""))
                        gapField.text = t.gap || ""
                    if (limitField.text !== (t.limit || ""))
                        limitField.text = t.limit || ""
                }

                Component.onCompleted: if (visible) syncAll()
                onVisibleChanged: if (visible) syncAll()

                Connections {
                    target: root
                    function onBacklogChanged() {
                        if (timingEditor.visible)
                            timingEditor.syncAll()
                    }
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: 8

                    Repeater {
                        model: (root.backlog.timing && root.backlog.timing.offered_kinds) ? root.backlog.timing.offered_kinds.length : 0
                        delegate: StyledButton {
                            required property int index
                            readonly property var kindOpt: (root.backlog.timing && root.backlog.timing.offered_kinds && index < root.backlog.timing.offered_kinds.length)
                                                           ? root.backlog.timing.offered_kinds[index]
                                                           : ({})
                            primary: root.backlog.timing && root.backlog.timing.kind === kindOpt.kind
                            compact: true
                            text: kindOpt.label || kindOpt.kind || ""
                            onClicked: bridge.dispatch({
                                type: "set_timing_kind",
                                kind: kindOpt.kind
                            })
                        }
                    }
                }

                // Weekly weekday selector
                Flow {
                    visible: root.backlog.timing && root.backlog.timing.kind === "weekly"
                    Layout.fillWidth: true
                    spacing: 8

                    Repeater {
                        model: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                        delegate: StyledButton {
                            required property int index
                            required property string modelData
                            compact: true
                            primary: root.backlog.timing && root.backlog.timing.days_of_week
                                     && root.backlog.timing.days_of_week.indexOf(index) !== -1
                            text: modelData
                            onClicked: bridge.dispatch({
                                type: "toggle_timing_day",
                                day: index
                            })
                        }
                    }
                }

                // Monthly days
                ColumnLayout {
                    visible: root.backlog.timing && root.backlog.timing.kind === "monthly"
                    Layout.fillWidth: true
                    spacing: 4

                    Label {
                        text: "Days of the month"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: daysOfMonthField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "days_of_month",
                            value: text
                        })
                    }
                }

                // Daily / Weekly / Monthly times
                ColumnLayout {
                    visible: root.backlog.timing && (
                                 root.backlog.timing.kind === "daily"
                                 || root.backlog.timing.kind === "weekly"
                                 || root.backlog.timing.kind === "monthly"
                             )
                    Layout.fillWidth: true
                    spacing: 4

                    Label {
                        text: "Times"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: timesField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "times",
                            value: text
                        })
                    }
                }

                // Interval every + unit
                ColumnLayout {
                    visible: root.backlog.timing && root.backlog.timing.kind === "interval"
                    Layout.fillWidth: true
                    spacing: 6

                    Label {
                        text: "Repeat every"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: everyField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "every",
                            value: text
                        })
                    }
                    RowLayout {
                        spacing: 8
                        Repeater {
                            model: (root.backlog.timing && root.backlog.timing.offered_units) ? root.backlog.timing.offered_units : []
                            delegate: StyledButton {
                                required property var modelData
                                compact: true
                                primary: root.backlog.timing && root.backlog.timing.unit === modelData.unit
                                text: modelData.label || modelData.unit
                                onClicked: bridge.dispatch({
                                    type: "set_timing_field",
                                    field: "unit",
                                    value: modelData.unit
                                })
                            }
                        }
                    }
                }

                // Interval + Once date & time
                ColumnLayout {
                    visible: root.backlog.timing && (
                                 root.backlog.timing.kind === "interval"
                                 || root.backlog.timing.kind === "once"
                             )
                    Layout.fillWidth: true
                    spacing: 4

                    Label {
                        text: root.backlog.timing && root.backlog.timing.kind === "interval" ? "First on" : "Day"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: dateField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "date",
                            value: text
                        })
                    }

                    Label {
                        text: root.backlog.timing && root.backlog.timing.kind === "interval" ? "At" : "Time"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: atField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "at",
                            value: text
                        })
                    }
                }

                // As needed fields
                ColumnLayout {
                    visible: root.backlog.timing && root.backlog.timing.kind === "as_needed"
                    Layout.fillWidth: true
                    spacing: 6

                    Label {
                        text: "At least this long between doses"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: gapField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "gap",
                            value: text
                        })
                    }
                    RowLayout {
                        spacing: 8
                        Repeater {
                            model: (root.backlog.timing && root.backlog.timing.offered_gap_units) ? root.backlog.timing.offered_gap_units : []
                            delegate: StyledButton {
                                required property var modelData
                                compact: true
                                primary: root.backlog.timing && root.backlog.timing.gap_unit === modelData.unit
                                text: modelData.label || modelData.unit
                                onClicked: bridge.dispatch({
                                    type: "set_timing_field",
                                    field: "gap_unit",
                                    value: modelData.unit
                                })
                            }
                        }
                    }
                    Label {
                        text: "No more than this many doses in 24 hours (optional)"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                    StyledTextField {
                        id: limitField
                        Layout.fillWidth: true
                        onTextEdited: bridge.dispatch({
                            type: "set_timing_field",
                            field: "limit",
                            value: text
                        })
                    }
                    Label {
                        Layout.fillWidth: true
                        text: "No times. Take it from Today when you need it; Today says when the next dose is allowed."
                        font.pixelSize: 12
                        color: theme.textSecondary
                        wrapMode: Text.Wrap
                    }
                }

                Label {
                    Layout.fillWidth: true
                    text: root.backlog.timing ? (root.backlog.timing.reading_text || "") : ""
                    font.pixelSize: 13
                    color: (root.backlog.timing && root.backlog.timing.reading_valid) ? theme.foreground : theme.warning
                    wrapMode: Text.Wrap
                }

                Label {
                    visible: !!(root.backlog.timing && root.backlog.timing.in_the_past && root.backlog.timing.past_warning)
                    Layout.fillWidth: true
                    text: root.backlog.timing ? (root.backlog.timing.past_warning || "") : ""
                    font.pixelSize: 12
                    color: theme.warning
                    wrapMode: Text.Wrap
                }

                RowLayout {
                    visible: !!(root.backlog.timing && root.backlog.timing.reading_valid)
                    Layout.fillWidth: true

                    StyledButton {
                        objectName: "commitTimingButton"
                        primary: true
                        text: root.backlog.timing ? (root.backlog.timing.submit_label || "Move to timeline") : "Move to timeline"
                        onClicked: bridge.dispatch({ type: "commit_timing" })
                    }
                }
            }
        }
    }
}
