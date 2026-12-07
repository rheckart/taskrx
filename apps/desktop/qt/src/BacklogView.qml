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
                        visible: !entry.in_flight
                        text: entry.timing_open ? "Cancel" : "Give it a time"
                        onClicked: bridge.dispatch({
                            type: "toggle_timing",
                            reminder_id: entry.reminder_id
                        })
                    }

                    Label {
                        visible: !!entry.in_flight
                        text: entry.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: !entry.in_flight && root.isSet(entry.recently_recorded_at_ms)
                        primary: !!entry.confirm_again
                        text: entry.confirm_again ? "Record again?" : "Record again"
                        onClicked: bridge.dispatch({
                            type: "backlog_record",
                            reminder_id: entry.reminder_id
                        })
                    }

                    StyledButton {
                        visible: !entry.in_flight && root.isSet(entry.recently_recorded_at_ms) && !!entry.can_undo_recent
                        text: "Undo"
                        onClicked: bridge.dispatch({
                            type: "undo_recent",
                            reminder_id: entry.reminder_id,
                            source: "backlog"
                        })
                    }

                    Label {
                        visible: !entry.in_flight && root.isSet(entry.recently_recorded_at_ms)
                        text: entry.recently_recorded_text || ""
                        font.pixelSize: 12
                        color: theme.success
                    }

                    StyledButton {
                        visible: !entry.in_flight && !root.isSet(entry.recently_recorded_at_ms)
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
                objectName: (!!entry.timing_open && !!root.backlog.timing) ? "timingEditor" : ""
                visible: !!entry.timing_open && !!root.backlog.timing
                highlighted: true
                Layout.fillWidth: true

                ScheduleEditor {
                    Layout.fillWidth: true
                    schedule: (root.backlog && root.backlog.timing) ? root.backlog.timing : ({})
                    kindAction: "set_timing_kind"
                    dayAction: "toggle_timing_day"
                    fieldAction: "set_timing_field"
                    targetScope: "timing"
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
