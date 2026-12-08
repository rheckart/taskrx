import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

Popup {
    id: dialog
    objectName: "spacingRulesDialog"
    property bool rightToLeft: false
    property var spacingRules: ({})

    readonly property var ruleItems: (dialog.spacingRules && dialog.spacingRules.items) ? dialog.spacingRules.items : []
    readonly property var candidates: (dialog.spacingRules && dialog.spacingRules.candidate_reminders) ? dialog.spacingRules.candidate_reminders : []
    readonly property var draft: (dialog.spacingRules && dialog.spacingRules.draft) ? dialog.spacingRules.draft : ({})
    readonly property string errorText: (dialog.draft && dialog.draft.error) ? dialog.draft.error : ""

    function syncDraftFields() {
        const d = dialog.draft || ({})
        const gap = d.min_gap_minutes || ""
        if (gapInput.text !== gap)
            gapInput.text = gap
        const lbl = d.label || ""
        if (labelInput.text !== lbl)
            labelInput.text = lbl
    }

    anchors.centerIn: Overlay.overlay
    width: Math.min(620, (Overlay.overlay ? Overlay.overlay.width : 720) - 48)
    height: Math.min(620, (Overlay.overlay ? Overlay.overlay.height : 680) - 48)
    modal: true
    focus: true
    padding: 20
    Material.roundedScale: theme.radius

    onDraftChanged: syncDraftFields()
    onOpened: syncDraftFields()
    onClosed: {
        if (dialog.spacingRules && dialog.spacingRules.open)
            bridge.dispatch({ type: "toggle_spacing_rules_panel", open: false })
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
            text: "Spacing rules" + (dialog.spacingRules && dialog.spacingRules.profile_name ? (" · " + dialog.spacingRules.profile_name) : "")
            font.pixelSize: 17
            font.bold: true
            color: theme.foreground
        }

        Label {
            Layout.fillWidth: true
            text: "User-declared minimum time gaps between two reminders. Splits shared batches and shows wait timing from your own rules only."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Label {
            objectName: "spacingRuleErrorLabel"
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
                    objectName: "spacingRulesEmpty"
                    visible: dialog.ruleItems.length === 0
                    Layout.fillWidth: true
                    text: "No spacing rules declared for this profile yet."
                    font.pixelSize: 13
                    color: theme.textSecondary
                }

                Repeater {
                    model: dialog.ruleItems.length
                    delegate: CardRow {
                        id: ruleCard
                        required property int index
                        readonly property var ruleItem: (index < dialog.ruleItems.length) ? dialog.ruleItems[index] : ({})
                        objectName: "spacingRuleCard_" + (ruleItem.id || "")
                        highlighted: !!ruleItem.editing
                        Layout.fillWidth: true

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 2

                                Label {
                                    Layout.fillWidth: true
                                    text: (ruleCard.ruleItem.reminder_a_name || "") + " ↔ " + (ruleCard.ruleItem.reminder_b_name || "")
                                    font.pixelSize: 14
                                    font.bold: true
                                    color: theme.foreground
                                    elide: Text.ElideRight
                                }

                                Label {
                                    Layout.fillWidth: true
                                    text: {
                                        const parts = [ruleCard.ruleItem.gap_text || ""]
                                        if (ruleCard.ruleItem.label)
                                            parts.push(ruleCard.ruleItem.label)
                                        if (!ruleCard.ruleItem.active)
                                            parts.push("Paused")
                                        return parts.join(" · ")
                                    }
                                    font.pixelSize: 12
                                    color: ruleCard.ruleItem.active ? theme.textSecondary : theme.warning
                                    wrapMode: Text.Wrap
                                }
                            }

                            StyledButton {
                                objectName: "toggleSpacingRuleButton_" + (ruleCard.ruleItem.id || "")
                                compact: true
                                text: ruleCard.ruleItem.active ? "Pause" : "Enable"
                                onClicked: bridge.dispatch({
                                    type: "toggle_spacing_rule_active",
                                    rule_id: ruleCard.ruleItem.id
                                })
                            }

                            StyledButton {
                                objectName: "editSpacingRuleButton_" + (ruleCard.ruleItem.id || "")
                                compact: true
                                text: "Edit"
                                onClicked: bridge.dispatch({
                                    type: "edit_spacing_rule",
                                    rule_id: ruleCard.ruleItem.id
                                })
                            }

                            StyledButton {
                                objectName: "deleteSpacingRuleButton_" + (ruleCard.ruleItem.id || "")
                                compact: true
                                text: "Delete"
                                onClicked: bridge.dispatch({
                                    type: "delete_spacing_rule",
                                    rule_id: ruleCard.ruleItem.id
                                })
                            }
                        }
                    }
                }

                // Add / Edit Spacing Rule form
                CardRow {
                    Layout.fillWidth: true

                    Label {
                        Layout.fillWidth: true
                        text: (dialog.draft && dialog.draft.rule_id) ? "Edit spacing rule" : "Add spacing rule"
                        font.pixelSize: 13
                        font.bold: true
                        color: theme.foreground
                    }

                    Label {
                        text: "First reminder"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: 6

                        Repeater {
                            model: dialog.candidates.length
                            delegate: StyledButton {
                                required property int index
                                readonly property var rem: (index < dialog.candidates.length) ? dialog.candidates[index] : ({})
                                objectName: "spacingRuleA_" + (rem.id || "")
                                compact: true
                                primary: (dialog.draft && dialog.draft.reminder_a_id) === rem.id
                                text: rem.name || ""
                                onClicked: bridge.dispatch({
                                    type: "set_spacing_rule_draft",
                                    reminder_a_id: rem.id
                                })
                            }
                        }
                    }

                    Label {
                        text: "Second reminder"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: 6

                        Repeater {
                            model: dialog.candidates.length
                            delegate: StyledButton {
                                required property int index
                                readonly property var rem: (index < dialog.candidates.length) ? dialog.candidates[index] : ({})
                                objectName: "spacingRuleB_" + (rem.id || "")
                                compact: true
                                primary: (dialog.draft && dialog.draft.reminder_b_id) === rem.id
                                text: rem.name || ""
                                onClicked: bridge.dispatch({
                                    type: "set_spacing_rule_draft",
                                    reminder_b_id: rem.id
                                })
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Label {
                            text: "Minimum gap (minutes)"
                            font.pixelSize: 12
                            color: theme.textSecondary
                        }

                        StyledTextField {
                            id: gapInput
                            objectName: "spacingRuleGapInput"
                            Layout.preferredWidth: 88
                            hint: "240"
                            onTextEdited: bridge.dispatch({
                                type: "set_spacing_rule_draft",
                                min_gap_minutes: text
                            })
                        }

                        StyledButton {
                            compact: true
                            text: "1h"
                            onClicked: bridge.dispatch({ type: "set_spacing_rule_draft", min_gap_minutes: "60" })
                        }

                        StyledButton {
                            compact: true
                            text: "2h"
                            onClicked: bridge.dispatch({ type: "set_spacing_rule_draft", min_gap_minutes: "120" })
                        }

                        StyledButton {
                            compact: true
                            text: "4h"
                            onClicked: bridge.dispatch({ type: "set_spacing_rule_draft", min_gap_minutes: "240" })
                        }

                        Item { Layout.fillWidth: true }
                    }

                    Label {
                        text: "Note (optional)"
                        font.pixelSize: 12
                        color: theme.textSecondary
                    }

                    StyledTextField {
                        id: labelInput
                        objectName: "spacingRuleLabelInput"
                        Layout.fillWidth: true
                        hint: "e.g. Keep 4 hours apart"
                        onTextEdited: bridge.dispatch({
                            type: "set_spacing_rule_draft",
                            label: text
                        })
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Item { Layout.fillWidth: true }

                        StyledButton {
                            visible: !!(dialog.draft && dialog.draft.rule_id)
                            compact: true
                            text: "Cancel edit"
                            onClicked: bridge.dispatch({ type: "cancel_edit_spacing_rule" })
                        }

                        StyledButton {
                            objectName: "saveSpacingRuleButton"
                            primary: true
                            enabled: !!(dialog.draft && dialog.draft.can_save)
                            text: (dialog.draft && dialog.draft.rule_id) ? "Save rule" : "Add rule"
                            onClicked: bridge.dispatch({ type: "save_spacing_rule" })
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
                objectName: "closeSpacingRulesDialogButton"
                text: "Close"
                onClicked: bridge.dispatch({ type: "toggle_spacing_rules_panel", open: false })
            }
        }
    }
}
