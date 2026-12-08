import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

Popup {
    id: dialog
    objectName: "plansDialog"
    property bool rightToLeft: false
    property var plans: ({})

    readonly property var planItems: (dialog.plans && dialog.plans.items) ? dialog.plans.items : []
    readonly property var candidates: (dialog.plans && dialog.plans.candidate_reminders) ? dialog.plans.candidate_reminders : []
    readonly property var draft: (dialog.plans && dialog.plans.draft) ? dialog.plans.draft : ({})
    readonly property var draftSteps: (dialog.draft && dialog.draft.steps) ? dialog.draft.steps : []
    readonly property string errorText: (dialog.draft && dialog.draft.error) ? dialog.draft.error : ""

    function syncDraftFields() {
        const d = dialog.draft || ({})
        if (planNameInput.text !== (d.name || ""))
            planNameInput.text = d.name || ""
        if (planAnchorDateInput.text !== (d.anchor_date || ""))
            planAnchorDateInput.text = d.anchor_date || ""
        if (planAnchorTimeInput.text !== (d.anchor_time || ""))
            planAnchorTimeInput.text = d.anchor_time || ""
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(720, (Overlay.overlay ? Overlay.overlay.width : 820) - 48)
    height: Math.min(640, (Overlay.overlay ? Overlay.overlay.height : 680) - 48)
    modal: true
    focus: true
    padding: 20
    Material.roundedScale: theme.radius

    onDraftChanged: syncDraftFields()
    onOpened: syncDraftFields()
    onClosed: {
        if (dialog.plans && dialog.plans.open)
            bridge.dispatch({ type: "toggle_plans_panel", open: false })
    }

    background: Rectangle {
        color: theme.background
        border.color: theme.border
        border.width: 1
        radius: theme.radius
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 10
        LayoutMirroring.enabled: dialog.rightToLeft
        LayoutMirroring.childrenInherit: true

        Label {
            Layout.fillWidth: true
            text: "Anchored plans" + (dialog.plans && dialog.plans.profile_name ? (" · " + dialog.plans.profile_name) : "")
            font.pixelSize: 17
            font.bold: true
            color: theme.foreground
        }

        Label {
            Layout.fillWidth: true
            text: "Coordinate reminders around one anchor moment (T0). Creating a plan or shifting T0 generates proposals for your review — nothing changes until you explicitly approve."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Label {
            objectName: "planErrorLabel"
            visible: dialog.errorText.length > 0
            Layout.fillWidth: true
            text: dialog.errorText
            font.pixelSize: 12
            color: theme.danger
            wrapMode: Text.Wrap
        }

        ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            ScrollBar.horizontal.policy: ScrollBar.AlwaysOff

            ColumnLayout {
                width: dialog.availableWidth - 12
                spacing: 10

                Label {
                    objectName: "plansEmpty"
                    visible: dialog.planItems.length === 0
                    Layout.fillWidth: true
                    text: "No anchored plans for this profile yet."
                    font.pixelSize: 13
                    color: theme.textSecondary
                }

                // Existing plans with Anchor Shift + Proposal Preview/Approve/Dismiss
                Repeater {
                    model: dialog.planItems.length
                    delegate: CardRow {
                        id: planCard
                        required property int index
                        readonly property var planItem: (index < dialog.planItems.length) ? dialog.planItems[index] : ({})
                        objectName: "planCard_" + (planItem.id || "")
                        highlighted: !!planItem.editing || (planItem.applicable_count || 0) > 0
                        Layout.fillWidth: true

                        Component.onCompleted: {
                            shiftDateField.text = planCard.planItem.anchor_date || ""
                            shiftTimeField.text = planCard.planItem.anchor_time || "09:00"
                        }

                        Connections {
                            target: dialog
                            function onPlansChanged() {
                                if (!shiftDateField.activeFocus)
                                    shiftDateField.text = planCard.planItem.anchor_date || ""
                                if (!shiftTimeField.activeFocus)
                                    shiftTimeField.text = planCard.planItem.anchor_time || "09:00"
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 2

                                Label {
                                    Layout.fillWidth: true
                                    text: planCard.planItem.name || ""
                                    font.pixelSize: 15
                                    font.bold: true
                                    color: theme.foreground
                                    elide: Text.ElideRight
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: "Anchor T0: " + (planCard.planItem.anchor_text || "")
                                    font.pixelSize: 12
                                    color: theme.textSecondary
                                }
                            }

                            StyledButton {
                                objectName: "editPlanButton_" + (planCard.planItem.id || "")
                                compact: true
                                text: "Edit"
                                onClicked: bridge.dispatch({
                                    type: "edit_plan",
                                    plan_id: planCard.planItem.id
                                })
                            }

                            StyledButton {
                                objectName: "deletePlanButton_" + (planCard.planItem.id || "")
                                compact: true
                                text: "Delete"
                                onClicked: bridge.dispatch({
                                    type: "delete_plan",
                                    plan_id: planCard.planItem.id
                                })
                            }
                        }

                        // Shift anchor T0 row
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            Label {
                                text: "Shift T0:"
                                font.pixelSize: 12
                                color: theme.textSecondary
                            }

                            StyledTextField {
                                id: shiftDateField
                                objectName: "shiftPlanDateInput_" + (planCard.planItem.id || "")
                                Layout.preferredWidth: 118
                                hint: "YYYY-MM-DD"
                            }

                            StyledTextField {
                                id: shiftTimeField
                                objectName: "shiftPlanTimeInput_" + (planCard.planItem.id || "")
                                Layout.preferredWidth: 80
                                hint: "09:00"
                            }

                            StyledButton {
                                objectName: "shiftPlanAnchorButton_" + (planCard.planItem.id || "")
                                compact: true
                                text: "Shift anchor"
                                onClicked: bridge.dispatch({
                                    type: "shift_plan_anchor",
                                    plan_id: planCard.planItem.id,
                                    anchor_date: shiftDateField.text,
                                    anchor_time: shiftTimeField.text
                                })
                            }

                            Item { Layout.fillWidth: true }
                        }

                        // Generated Plan Proposals preview
                        Label {
                            visible: (planCard.planItem.proposals || []).length > 0
                            text: "Proposed changes (review before applying):"
                            font.pixelSize: 12
                            font.bold: true
                            color: theme.textSecondary
                        }

                        Repeater {
                            model: planCard.planItem.proposals || []
                            delegate: RowLayout {
                                required property var modelData
                                visible: !modelData.dismissed
                                objectName: "planProposalRow_" + (planCard.planItem.id || "") + "_" + (modelData.step_id || "")
                                Layout.fillWidth: true
                                spacing: 8

                                Label {
                                    Layout.fillWidth: true
                                    text: modelData.line || ""
                                    font.pixelSize: 12
                                    color: modelData.applies ? theme.foreground : theme.textSecondary
                                    wrapMode: Text.Wrap
                                }

                                StyledButton {
                                    objectName: "approvePlanStepButton_" + (planCard.planItem.id || "") + "_" + (modelData.step_id || "")
                                    visible: !!modelData.applies
                                    compact: true
                                    primary: true
                                    text: "Approve"
                                    onClicked: bridge.dispatch({
                                        type: "approve_plan_proposal",
                                        plan_id: planCard.planItem.id,
                                        step_id: modelData.step_id
                                    })
                                }

                                StyledButton {
                                    objectName: "dismissPlanStepButton_" + (planCard.planItem.id || "") + "_" + (modelData.step_id || "")
                                    visible: !!modelData.applies
                                    compact: true
                                    text: "Dismiss"
                                    onClicked: bridge.dispatch({
                                        type: "dismiss_plan_proposal",
                                        plan_id: planCard.planItem.id,
                                        step_id: modelData.step_id
                                    })
                                }
                            }
                        }

                        RowLayout {
                            visible: (planCard.planItem.applicable_count || 0) > 0
                            Layout.fillWidth: true
                            spacing: 8

                            Item { Layout.fillWidth: true }

                            StyledButton {
                                objectName: "approveAllPlanButton_" + (planCard.planItem.id || "")
                                compact: true
                                primary: true
                                text: "Approve all (" + (planCard.planItem.applicable_count || 0) + ")"
                                onClicked: bridge.dispatch({
                                    type: "approve_plan_proposal",
                                    plan_id: planCard.planItem.id
                                })
                            }

                            StyledButton {
                                compact: true
                                text: "Dismiss all"
                                onClicked: bridge.dispatch({
                                    type: "dismiss_plan_proposal",
                                    plan_id: planCard.planItem.id
                                })
                            }
                        }
                    }
                }

                // Create / Edit Plan form
                CardRow {
                    Layout.fillWidth: true

                    Label {
                        Layout.fillWidth: true
                        text: (dialog.draft && dialog.draft.plan_id) ? "Edit plan" : "New anchored plan"
                        font.pixelSize: 14
                        font.bold: true
                        color: theme.foreground
                    }

                    Label {
                        text: "Plan name"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledTextField {
                        id: planNameInput
                        objectName: "planNameInput"
                        Layout.fillWidth: true
                        hint: "e.g. Procedure prep, Flight schedule"
                        onTextEdited: bridge.dispatch({
                            type: "set_plan_draft_field",
                            field: "name",
                            value: text
                        })
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Label {
                            text: "Anchor date (T0)"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledTextField {
                            id: planAnchorDateInput
                            objectName: "planAnchorDateInput"
                            Layout.preferredWidth: 120
                            hint: "YYYY-MM-DD"
                            onTextEdited: bridge.dispatch({
                                type: "set_plan_draft_field",
                                field: "anchor_date",
                                value: text
                            })
                        }

                        Label {
                            text: "Time"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledTextField {
                            id: planAnchorTimeInput
                            objectName: "planAnchorTimeInput"
                            Layout.preferredWidth: 84
                            hint: "09:00"
                            onTextEdited: bridge.dispatch({
                                type: "set_plan_draft_field",
                                field: "anchor_time",
                                value: text
                            })
                        }

                        Item { Layout.fillWidth: true }
                    }

                    Label {
                        text: "Steps"
                        font.pixelSize: 12
                        font.bold: true
                        color: theme.textSecondary
                    }

                    Repeater {
                        model: dialog.draftSteps.length
                        delegate: Rectangle {
                            id: stepBox
                            required property int index
                            readonly property var stepDraft: (index < dialog.draftSteps.length) ? dialog.draftSteps[index] : ({})
                            Layout.fillWidth: true
                            implicitHeight: stepCol.implicitHeight + 16
                            radius: Math.min(8, theme.radius)
                            color: theme.background
                            border.width: 1
                            border.color: theme.border

                            function syncStepInputs() {
                                const sd = stepBox.stepDraft || ({})
                                if (stepDaysInput.text !== (sd.offset_days || ""))
                                    stepDaysInput.text = sd.offset_days || ""
                                if (stepTimeInput.text !== (sd.time || ""))
                                    stepTimeInput.text = sd.time || ""
                                if (stepMinutesInput.text !== (sd.offset_minutes || ""))
                                    stepMinutesInput.text = sd.offset_minutes || ""
                            }

                            Component.onCompleted: syncStepInputs()
                            onStepDraftChanged: syncStepInputs()

                            ColumnLayout {
                                id: stepCol
                                anchors.fill: parent
                                anchors.margins: 8
                                spacing: 6

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Label {
                                        text: "Step " + (stepBox.index + 1)
                                        font.pixelSize: 12
                                        font.bold: true
                                        color: theme.foreground
                                    }

                                    Item { Layout.fillWidth: true }

                                    StyledButton {
                                        visible: dialog.draftSteps.length > 1
                                        compact: true
                                        text: "Remove"
                                        onClicked: bridge.dispatch({
                                            type: "remove_plan_step",
                                            index: stepBox.index
                                        })
                                    }
                                }

                                Flow {
                                    Layout.fillWidth: true
                                    spacing: 6

                                    Repeater {
                                        model: dialog.candidates.length
                                        delegate: StyledButton {
                                            required property int index
                                            readonly property var rem: (index < dialog.candidates.length) ? dialog.candidates[index] : ({})
                                            objectName: "planStepReminder_" + stepBox.index + "_" + (rem.id || "")
                                            compact: true
                                            primary: (stepBox.stepDraft.reminder_id || "") === rem.id
                                            text: rem.name || ""
                                            onClicked: bridge.dispatch({
                                                type: "set_plan_step_field",
                                                index: stepBox.index,
                                                field: "reminder_id",
                                                value: rem.id
                                            })
                                        }
                                    }
                                }

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 6

                                    StyledButton {
                                        compact: true
                                        primary: (stepBox.stepDraft.offset_mode || "civil_day_time") === "civil_day_time"
                                        text: "Day + time"
                                        onClicked: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "offset_mode",
                                            value: "civil_day_time"
                                        })
                                    }

                                    StyledButton {
                                        compact: true
                                        primary: stepBox.stepDraft.offset_mode === "minutes_from_anchor"
                                        text: "Minutes from T0"
                                        onClicked: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "offset_mode",
                                            value: "minutes_from_anchor"
                                        })
                                    }

                                    Item { Layout.fillWidth: true }

                                    StyledButton {
                                        compact: true
                                        primary: (stepBox.stepDraft.action || "update_schedule") === "update_schedule"
                                        text: "Update schedule"
                                        onClicked: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "action",
                                            value: "update_schedule"
                                        })
                                    }

                                    StyledButton {
                                        compact: true
                                        primary: stepBox.stepDraft.action === "override_occurrence"
                                        text: "Move occurrence"
                                        onClicked: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "action",
                                            value: "override_occurrence"
                                        })
                                    }
                                }

                                RowLayout {
                                    visible: (stepBox.stepDraft.offset_mode || "civil_day_time") === "civil_day_time"
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Label {
                                        text: "Days from T0"
                                        font.pixelSize: 12
                                        color: theme.textSecondary
                                    }

                                    StyledTextField {
                                        id: stepDaysInput
                                        objectName: "planStepDaysInput_" + stepBox.index
                                        Layout.preferredWidth: 68
                                        hint: "-1"
                                        onTextEdited: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "offset_days",
                                            value: text
                                        })
                                    }

                                    Label {
                                        text: "Time"
                                        font.pixelSize: 12
                                        color: theme.textSecondary
                                    }

                                    StyledTextField {
                                        id: stepTimeInput
                                        objectName: "planStepTimeInput_" + stepBox.index
                                        Layout.preferredWidth: 84
                                        hint: "18:00"
                                        onTextEdited: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "time",
                                            value: text
                                        })
                                    }

                                    Item { Layout.fillWidth: true }
                                }

                                RowLayout {
                                    visible: stepBox.stepDraft.offset_mode === "minutes_from_anchor"
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Label {
                                        text: "Minutes from T0"
                                        font.pixelSize: 12
                                        color: theme.textSecondary
                                    }

                                    StyledTextField {
                                        id: stepMinutesInput
                                        objectName: "planStepMinutesInput_" + stepBox.index
                                        Layout.preferredWidth: 88
                                        hint: "-60"
                                        onTextEdited: bridge.dispatch({
                                            type: "set_plan_step_field",
                                            index: stepBox.index,
                                            field: "offset_minutes",
                                            value: text
                                        })
                                    }

                                    Item { Layout.fillWidth: true }
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        StyledButton {
                            objectName: "addPlanStepButton"
                            compact: true
                            text: "+ Add step"
                            onClicked: bridge.dispatch({ type: "add_plan_step" })
                        }

                        Item { Layout.fillWidth: true }

                        StyledButton {
                            visible: !!(dialog.draft && dialog.draft.plan_id)
                            compact: true
                            text: "Cancel edit"
                            onClicked: bridge.dispatch({ type: "cancel_edit_plan" })
                        }

                        StyledButton {
                            objectName: "savePlanButton"
                            primary: true
                            text: (dialog.draft && dialog.draft.plan_id) ? "Save plan" : "Create plan"
                            onClicked: bridge.dispatch({ type: "save_plan" })
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }

            StyledButton {
                objectName: "closePlansDialogButton"
                text: "Close"
                onClicked: bridge.dispatch({ type: "toggle_plans_panel", open: false })
            }
        }
    }
}
