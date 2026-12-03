import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var catchUp: ({})
    property bool connected: false

    spacing: 10

    Label {
        objectName: "catchUpEmpty"
        visible: (root.catchUp.days || []).length === 0
        text: root.catchUp.empty_text || "Nothing missed in the last week."
        font.pixelSize: 14
        color: theme.textSecondary
    }

    RowLayout {
        visible: (root.catchUp.days || []).length > 0
        Layout.fillWidth: true
        spacing: 8

        Label {
            Layout.fillWidth: true
            text: "Answered late, a dose or task is recorded at the time it was due."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        StyledButton {
            objectName: "undoLateButton"
            visible: !!root.catchUp.bulk_undo
            text: root.catchUp.bulk_undo ? (root.catchUp.bulk_undo.label || ("Undo: " + root.catchUp.bulk_undo.message)) : ""
            onClicked: bridge.dispatch({ type: "undo_late" })
        }

        StyledButton {
            objectName: "takeAllLateButton"
            visible: root.connected && !root.catchUp.batch_in_flight
            primary: true
            text: "All taken"
            onClicked: bridge.dispatch({
                type: "catch_up_answer",
                scope: "all",
                take: true
            })
        }

        StyledButton {
            objectName: "skipAllLateButton"
            visible: root.connected && !root.catchUp.batch_in_flight
            text: "All skipped"
            onClicked: bridge.dispatch({
                type: "catch_up_answer",
                scope: "all",
                take: false
            })
        }
    }

    Repeater {
        model: root.catchUp.days || []
        delegate: ColumnLayout {
            required property var modelData
            Layout.fillWidth: true
            spacing: 8

            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                Layout.topMargin: 4

                Label {
                    Layout.fillWidth: true
                    text: modelData.day_text || ""
                    font.pixelSize: 12
                    font.bold: true
                    color: theme.textSecondary
                }

                StyledButton {
                    visible: root.connected && !root.catchUp.batch_in_flight && !!modelData.can_batch_day
                    compact: true
                    text: "Day taken"
                    onClicked: bridge.dispatch({
                        type: "catch_up_answer",
                        scope: "day",
                        take: true,
                        day_start_ms: modelData.day_start_ms
                    })
                }

                StyledButton {
                    visible: root.connected && !root.catchUp.batch_in_flight && !!modelData.can_batch_day
                    compact: true
                    text: "Day skipped"
                    onClicked: bridge.dispatch({
                        type: "catch_up_answer",
                        scope: "day",
                        take: false,
                        day_start_ms: modelData.day_start_ms
                    })
                }
            }

            Repeater {
                model: modelData.rows || []
                delegate: CardRow {
                    required property var modelData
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
                            text: modelData.status_text || (modelData.kind === "task" ? "Overdue" : "Missed")
                            font.pixelSize: 12
                            color: theme.danger
                        }

                        Label {
                            visible: root.connected && !!modelData.in_flight
                            text: modelData.waiting_word || "Saving…"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledButton {
                            visible: root.connected && !modelData.in_flight && !root.catchUp.batch_in_flight
                            primary: true
                            text: modelData.take_label || (modelData.kind === "task" ? "Done" : "Taken")
                            onClicked: bridge.dispatch({
                                type: "catch_up_answer",
                                scope: "row",
                                take: true,
                                reminder_id: modelData.reminder_id,
                                scheduled_time_ms: modelData.scheduled_time_ms
                            })
                        }

                        StyledButton {
                            visible: root.connected && !modelData.in_flight && !root.catchUp.batch_in_flight
                            text: "Skipped"
                            onClicked: bridge.dispatch({
                                type: "catch_up_answer",
                                scope: "row",
                                take: false,
                                reminder_id: modelData.reminder_id,
                                scheduled_time_ms: modelData.scheduled_time_ms
                            })
                        }
                    }
                }
            }
        }
    }
}
