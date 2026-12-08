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
        text: "External notices"
        font.pixelSize: 14
        font.bold: true
        color: theme.foreground
    }

    Label {
        Layout.fillWidth: true
        text: "Messages your watched senders sent. External notices never move medications; nothing changes until you choose."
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
                        visible: !noticeItem.in_flight && !!modelData.applies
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

    // Clearly separated user-authored Anchored Plan Proposals (ADR 0024)
    ColumnLayout {
        objectName: "planProposalsSection"
        Layout.fillWidth: true
        Layout.topMargin: 12
        spacing: 8

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Label {
                Layout.fillWidth: true
                text: "Anchored plan proposals"
                font.pixelSize: 14
                font.bold: true
                color: theme.foreground
            }

            StyledButton {
                objectName: "managePlansFromProposalsButton"
                compact: true
                text: "Manage plans"
                onClicked: bridge.dispatch({ type: "toggle_plans_panel", open: true })
            }
        }

        Label {
            Layout.fillWidth: true
            text: "Proposals generated from your own anchored Plans. Nothing changes until you explicitly approve."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Label {
            objectName: "planProposalsEmpty"
            visible: (root.proposals.plan_proposals || []).length === 0
            text: "No plan proposals waiting."
            font.pixelSize: 13
            color: theme.textSecondary
        }

        Repeater {
            model: root.proposals.plan_proposals || []
            delegate: CardRow {
                required property var modelData
                readonly property var planGroup: modelData
                objectName: "planProposalGroupCard_" + (planGroup.plan_id || "")
                highlighted: true
                Layout.fillWidth: true

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    Label {
                        Layout.fillWidth: true
                        text: planGroup.plan_name || ""
                        font.pixelSize: 15
                        font.bold: true
                        color: theme.foreground
                        elide: Text.ElideRight
                    }

                    Label {
                        text: planGroup.anchor_text ? ("Anchor T0: " + planGroup.anchor_text) : ""
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }
                }

                Repeater {
                    model: planGroup.proposals || []
                    delegate: RowLayout {
                        required property var modelData
                        visible: !modelData.dismissed
                        Layout.fillWidth: true
                        spacing: 8

                        Label {
                            Layout.fillWidth: true
                            text: modelData.line || ""
                            font.pixelSize: 13
                            color: modelData.applies ? theme.foreground : theme.textSecondary
                            wrapMode: Text.Wrap
                        }

                        StyledButton {
                            objectName: "proposalsApproveStep_" + (planGroup.plan_id || "") + "_" + (modelData.step_id || "")
                            visible: !!modelData.applies
                            compact: true
                            primary: true
                            text: "Approve"
                            onClicked: bridge.dispatch({
                                type: "approve_plan_proposal",
                                plan_id: planGroup.plan_id,
                                step_id: modelData.step_id
                            })
                        }

                        StyledButton {
                            objectName: "proposalsDismissStep_" + (planGroup.plan_id || "") + "_" + (modelData.step_id || "")
                            visible: !!modelData.applies
                            compact: true
                            text: "Dismiss"
                            onClicked: bridge.dispatch({
                                type: "dismiss_plan_proposal",
                                plan_id: planGroup.plan_id,
                                step_id: modelData.step_id
                            })
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8

                    Item { Layout.fillWidth: true }

                    StyledButton {
                        objectName: "proposalsApproveAll_" + (planGroup.plan_id || "")
                        visible: (planGroup.applicable_count || 0) > 1
                        primary: true
                        text: "Approve all"
                        onClicked: bridge.dispatch({
                            type: "approve_plan_proposal",
                            plan_id: planGroup.plan_id
                        })
                    }

                    StyledButton {
                        objectName: "proposalsDismissAll_" + (planGroup.plan_id || "")
                        visible: (planGroup.applicable_count || 0) > 0
                        text: "Dismiss all"
                        onClicked: bridge.dispatch({
                            type: "dismiss_plan_proposal",
                            plan_id: planGroup.plan_id
                        })
                    }
                }
            }
        }
    }
}
