import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var today: ({})
    property var badges: ({})
    property bool connected: false

    signal rescheduleRequested(var row)

    spacing: 10

    function isSet(v) {
        return v !== undefined && v !== null
    }

    function toneColor(tone) {
        if (tone === "success")
            return theme.success
        if (tone === "danger")
            return theme.danger
        if (tone === "warning")
            return theme.warning
        return theme.textSecondary
    }

    function openReschedule(row) {
        root.rescheduleRequested(row)
    }

    // Header: Medications / Tasks tabs, day pager, Show/Hide done
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        StyledButton {
            objectName: "tabMedications"
            primary: root.today.tab === "medication"
            text: root.badges && root.badges.medications > 0
                  ? ("Medications " + root.badges.medications)
                  : "Medications"
            onClicked: bridge.dispatch({ type: "switch_tab", tab: "medication" })
        }

        StyledButton {
            objectName: "tabTasks"
            primary: root.today.tab === "task"
            text: root.badges && root.badges.tasks > 0
                  ? ("Tasks " + root.badges.tasks)
                  : "Tasks"
            onClicked: bridge.dispatch({ type: "switch_tab", tab: "task" })
        }

        Item {
            visible: root.today.tab === "medication"
            Layout.preferredWidth: 8
        }

        StyledButton {
            objectName: "previousDayButton"
            visible: root.today.tab === "medication"
            text: "‹"
            compact: true
            onClicked: bridge.dispatch({ type: "change_day", delta: -1 })
        }

        Label {
            objectName: "dayHeading"
            visible: root.today.tab === "medication"
            text: root.today.day_heading || "Today"
            font.pixelSize: 18
            font.bold: true
            color: theme.foreground
        }

        StyledButton {
            objectName: "nextDayButton"
            visible: root.today.tab === "medication" && !!root.today.can_go_next_day
            text: "›"
            compact: true
            onClicked: bridge.dispatch({ type: "change_day", delta: 1 })
        }

        Item { Layout.fillWidth: true }

        StyledButton {
            objectName: "hideDoneButton"
            text: root.today.hide_done ? "Show done" : "Hide done"
            onClicked: bridge.dispatch({ type: "toggle_hide_done" })
        }
    }

    // Medications tab
    ColumnLayout {
        visible: root.today.tab === "medication"
        Layout.fillWidth: true
        spacing: 8

        // As-Needed section
        Label {
            visible: root.today.day_offset === 0 && (root.today.as_needed || []).length > 0
            text: "As needed"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.day_offset === 0 ? (root.today.as_needed || []) : []
            delegate: CardRow {
                required property var modelData
                Layout.fillWidth: true

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label {
                            Layout.fillWidth: true
                            text: modelData.name
                            font.pixelSize: 15
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }
                        Label {
                            visible: !!modelData.dosage
                            Layout.fillWidth: true
                            text: modelData.dosage || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        text: modelData.status_text || ""
                        font.pixelSize: 12
                        color: modelData.ready ? theme.success : theme.textSecondary
                    }

                    Label {
                        visible: root.connected && !!modelData.in_flight
                        text: modelData.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && !root.isSet(modelData.recently_recorded_at_ms)
                        primary: !!modelData.ready
                        text: modelData.take_label || "Take now"
                        onClicked: bridge.dispatch({
                            type: "take_as_needed",
                            reminder_id: modelData.reminder_id
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms)
                        primary: !!modelData.confirm_again
                        text: modelData.confirm_again ? "Take again?" : "Take again"
                        onClicked: bridge.dispatch({
                            type: "take_as_needed",
                            reminder_id: modelData.reminder_id
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms) && !!modelData.can_undo_recent
                        text: "Undo"
                        onClicked: bridge.dispatch({
                            type: "undo_recent",
                            reminder_id: modelData.reminder_id,
                            source: "as_needed"
                        })
                    }

                    Label {
                        visible: root.connected && !modelData.in_flight && root.isSet(modelData.recently_recorded_at_ms)
                        text: modelData.recently_recorded_text || ""
                        font.pixelSize: 12
                        color: theme.success
                    }
                }
            }
        }

        // Batch slots bar (when >=2 doses are due at the same moment)
        Label {
            visible: (root.today.batch_slots || []).length > 0
            text: "Due together"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.batch_slots || []
            delegate: CardRow {
                required property var modelData
                highlighted: true
                Layout.fillWidth: true
                objectName: "batchSlotCard"

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    Label {
                        Layout.preferredWidth: 64
                        text: modelData.time_text || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label {
                            Layout.fillWidth: true
                            text: modelData.title || ""
                            font.pixelSize: 14
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }
                        Label {
                            Layout.fillWidth: true
                            text: modelData.body || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            wrapMode: Text.Wrap
                        }
                    }

                    Label {
                        visible: root.connected && !!modelData.in_flight
                        text: modelData.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight
                        primary: true
                        text: "Take all"
                        onClicked: bridge.dispatch({
                            type: "batch_answer",
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "take"
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight
                        text: "Snooze all"
                        onClicked: bridge.dispatch({
                            type: "batch_answer",
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "snooze"
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight
                        text: "Skip all"
                        onClicked: bridge.dispatch({
                            type: "batch_answer",
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "skip"
                        })
                    }
                }
            }
        }

        Label {
            visible: (root.today.day_offset === 0 && (root.today.as_needed || []).length > 0)
                     || (root.today.batch_slots || []).length > 0
            text: "Scheduled"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Label {
            objectName: "medicationsEmpty"
            visible: (root.today.medications || []).length === 0 && !!(root.today.medications_empty_text)
            text: root.today.medications_empty_text || ""
            font.pixelSize: 14
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.medications || []
            delegate: CardRow {
                required property var modelData
                highlighted: !!modelData.is_next
                Layout.fillWidth: true

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    Label {
                        Layout.preferredWidth: 64
                        text: modelData.time_text || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label {
                            Layout.fillWidth: true
                            text: modelData.name || ""
                            font.pixelSize: 15
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }
                        Label {
                            visible: !!modelData.dosage
                            Layout.fillWidth: true
                            text: modelData.dosage || ""
                            font.pixelSize: 12
                            color: theme.textSecondary
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        visible: !!modelData.is_next
                        text: "NEXT"
                        font.pixelSize: 11
                        font.bold: true
                        color: theme.accent
                    }

                    Label {
                        text: modelData.status_text || ""
                        font.pixelSize: 12
                        color: root.toneColor(modelData.status_tone)
                    }

                    Label {
                        visible: root.connected && !!modelData.in_flight
                        text: modelData.waiting_word || "Saving…"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && !!modelData.answerable
                        primary: true
                        text: modelData.take_label || "Take"
                        onClicked: bridge.dispatch({
                            type: "answer",
                            reminder_id: modelData.reminder_id,
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "take"
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && !!modelData.answerable
                        text: "Snooze"
                        onClicked: bridge.dispatch({
                            type: "answer",
                            reminder_id: modelData.reminder_id,
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "snooze"
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && !!modelData.answerable
                        text: "Skip"
                        onClicked: bridge.dispatch({
                            type: "answer",
                            reminder_id: modelData.reminder_id,
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "skip"
                        })
                    }

                    StyledButton {
                        visible: root.connected && !modelData.in_flight && !!modelData.undoable
                        text: "Undo"
                        onClicked: bridge.dispatch({
                            type: "answer",
                            reminder_id: modelData.reminder_id,
                            scheduled_time_ms: modelData.scheduled_time_ms,
                            action: "reopen"
                        })
                    }
                }
            }
        }
    }

    // Tasks tab
    ColumnLayout {
        visible: root.today.tab === "task"
        Layout.fillWidth: true
        spacing: 8

        Label {
            objectName: "tasksEmpty"
            visible: !!(root.today.tasks_empty_text)
                     && (root.today.overdue || []).length === 0
                     && (root.today.due_today || []).length === 0
                     && (root.today.upcoming || []).length === 0
            text: root.today.tasks_empty_text || ""
            font.pixelSize: 14
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        // Overdue
        Label {
            visible: (root.today.overdue || []).length > 0
            text: "Overdue"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.overdue || []
            delegate: taskRowDelegate
        }

        // Due today
        Label {
            visible: (root.today.due_today || []).length > 0
            text: "Due today"
            font.pixelSize: 12
            font.bold: true
            color: theme.textSecondary
            Layout.topMargin: 4
        }

        Repeater {
            model: root.today.due_today || []
            delegate: taskRowDelegate
        }

        // Upcoming days
        Repeater {
            model: root.today.upcoming || []
            delegate: ColumnLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: 8

                Label {
                    text: modelData.day_text || ""
                    font.pixelSize: 12
                    font.bold: true
                    color: theme.textSecondary
                    Layout.topMargin: 4
                }

                Repeater {
                    model: modelData.rows || []
                    delegate: taskRowDelegate
                }
            }
        }
    }

    Component {
        id: taskRowDelegate

        CardRow {
            required property var modelData
            highlighted: !!modelData.is_next
            Layout.fillWidth: true

            RowLayout {
                Layout.fillWidth: true
                spacing: 12

                Label {
                    Layout.preferredWidth: 64
                    text: modelData.time_text || ""
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Label {
                        Layout.fillWidth: true
                        text: modelData.name || ""
                        font.pixelSize: 15
                        font.bold: true
                        color: theme.foreground
                        elide: Text.ElideRight
                    }
                    Label {
                        visible: !!modelData.dosage
                        Layout.fillWidth: true
                        text: modelData.dosage || ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                        elide: Text.ElideRight
                    }
                }

                Label {
                    text: modelData.status_text || ""
                    font.pixelSize: 12
                    color: root.toneColor(modelData.status_tone)
                }

                Label {
                    visible: root.connected && !!modelData.in_flight
                    text: modelData.waiting_word || "Saving…"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledButton {
                    visible: root.connected && !modelData.in_flight && !!modelData.answerable
                    primary: true
                    text: modelData.take_label || "Done"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "take"
                    })
                }

                StyledButton {
                    visible: root.connected && !modelData.in_flight && !!modelData.answerable
                    text: "Snooze"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "snooze"
                    })
                }

                StyledButton {
                    visible: root.connected && !modelData.in_flight && !!modelData.answerable
                    text: "Skip"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "skip"
                    })
                }

                StyledButton {
                    visible: root.connected && !modelData.in_flight && !!modelData.can_reschedule
                    text: "Reschedule"
                    onClicked: root.openReschedule(modelData)
                }

                StyledButton {
                    visible: root.connected && !modelData.in_flight && !!modelData.undoable
                    text: "Undo"
                    onClicked: bridge.dispatch({
                        type: "answer",
                        reminder_id: modelData.reminder_id,
                        scheduled_time_ms: modelData.scheduled_time_ms,
                        action: "reopen"
                    })
                }
            }
        }
    }
}
