import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var proposals: ({})
    property bool connected: false

    spacing: 10

    Label {
        Layout.fillWidth: true
        text: "Messages your watched senders sent. Nothing changes until you choose."
        font.pixelSize: 12
        color: theme.textSecondary
        wrapMode: Text.Wrap
    }

    Label {
        objectName: "proposalsEmpty"
        visible: (root.proposals.notices || []).length === 0
        text: root.proposals.empty_text || "No notices waiting."
        font.pixelSize: 14
        color: theme.textSecondary
    }

    Repeater {
        model: root.proposals.notices || []
        delegate: CardRow {
            required property var modelData
            readonly property var noticeItem: modelData
            Layout.fillWidth: true

            RowLayout {
                Layout.fillWidth: true
                spacing: 12

                Label {
                    Layout.fillWidth: true
                    text: noticeItem.title || ""
                    font.pixelSize: 16
                    font.bold: true
                    color: theme.foreground
                    elide: Text.ElideRight
                }

                Label {
                    text: noticeItem.received_text || noticeItem.source_value || ""
                    font.pixelSize: 12
                    color: theme.textSecondary
                }
            }

            Label {
                visible: !!noticeItem.sentence
                Layout.fillWidth: true
                text: noticeItem.sentence || ""
                font.pixelSize: 13
                color: theme.foreground
                wrapMode: Text.Wrap
            }

            Label {
                Layout.fillWidth: true
                text: noticeItem.reading_text || ""
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }

            Repeater {
                model: noticeItem.offers || []
                delegate: RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 10

                    Label {
                        Layout.fillWidth: true
                        text: modelData.line || ""
                        font.pixelSize: 13
                        color: theme.foreground
                        wrapMode: Text.Wrap
                    }

                    StyledButton {
                        visible: root.connected && !noticeItem.in_flight && !!modelData.applies
                        primary: true
                        text: "Move it"
                        onClicked: bridge.dispatch({
                            type: "proposal_apply",
                            notice_id: noticeItem.id,
                            reminder_id: modelData.reminder_id
                        })
                    }
                }
            }

            RowLayout {
                visible: root.connected
                Layout.fillWidth: true
                spacing: 8

                Item { Layout.fillWidth: true }

                Label {
                    visible: !!noticeItem.in_flight
                    text: noticeItem.waiting_word || "Saving…"
                    font.pixelSize: 12
                    color: theme.textSecondary
                }

                StyledButton {
                    visible: !noticeItem.in_flight
                    text: noticeItem.new_task_label || "New task"
                    onClicked: bridge.dispatch({
                        type: "proposal_new_task",
                        notice_id: noticeItem.id
                    })
                }

                StyledButton {
                    visible: !noticeItem.in_flight
                    text: "Dismiss"
                    onClicked: bridge.dispatch({
                        type: "proposal_dismiss",
                        notice_id: noticeItem.id
                    })
                }
            }
        }
    }
}
