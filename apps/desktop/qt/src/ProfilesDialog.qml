import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

Popup {
    id: dialog
    objectName: "profilesDialog"
    property bool rightToLeft: false
    property var profiles: ({})
    property string renamingProfileId: ""

    readonly property var profileItems: (dialog.profiles && dialog.profiles.items) ? dialog.profiles.items : []
    readonly property string draftText: (dialog.profiles && dialog.profiles.draft) ? dialog.profiles.draft : ""
    readonly property string errorText: (dialog.profiles && dialog.profiles.error) ? dialog.profiles.error : ""

    function syncDraft() {
        if (newProfileInput.text !== dialog.draftText)
            newProfileInput.text = dialog.draftText
    }

    anchors.centerIn: Overlay.overlay
    modal: true
    focus: true
    padding: 24
    Material.roundedScale: theme.radius

    onDraftTextChanged: syncDraft()
    onOpened: {
        dialog.renamingProfileId = ""
        syncDraft()
    }
    onClosed: {
        dialog.renamingProfileId = ""
        if (dialog.profiles && dialog.profiles.panel_open)
            bridge.dispatch({ type: "toggle_profiles_panel", open: false })
    }

    background: Rectangle {
        color: theme.background
        border.color: theme.border
        border.width: 1
        radius: theme.radius
    }

    ColumnLayout {
        implicitWidth: 460
        spacing: 12
        LayoutMirroring.enabled: dialog.rightToLeft
        LayoutMirroring.childrenInherit: true

        Label {
            Layout.fillWidth: true
            text: "Profiles"
            font.pixelSize: 17
            font.bold: true
            color: theme.foreground
        }

        Label {
            Layout.fillWidth: true
            text: "Keep separate medication and task timelines for yourself and the people you care for."
            font.pixelSize: 12
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        Label {
            objectName: "profileErrorLabel"
            visible: dialog.errorText.length > 0
            Layout.fillWidth: true
            text: dialog.errorText
            font.pixelSize: 12
            color: theme.danger
            wrapMode: Text.Wrap
        }

        Repeater {
            model: dialog.profileItems.length
            delegate: CardRow {
                id: profileCard
                required property int index
                readonly property var profileItem: (index < dialog.profileItems.length)
                                                   ? dialog.profileItems[index]
                                                   : ({})
                readonly property bool isRenaming: dialog.renamingProfileId === (profileItem.id || "")

                objectName: "profileCard_" + (profileItem.id || "")
                highlighted: !!profileItem.active
                Layout.fillWidth: true

                RowLayout {
                    visible: !profileCard.isRenaming
                    Layout.fillWidth: true
                    spacing: 8

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Label {
                            objectName: "profileName_" + (profileCard.profileItem.id || "")
                            Layout.fillWidth: true
                            text: profileCard.profileItem.name || ""
                            font.pixelSize: 14
                            font.bold: true
                            color: theme.foreground
                            elide: Text.ElideRight
                        }

                        Label {
                            visible: !!profileCard.profileItem.is_default || !!profileCard.profileItem.active
                            Layout.fillWidth: true
                            text: {
                                const def = !!profileCard.profileItem.is_default
                                const act = !!profileCard.profileItem.active
                                if (def && act)
                                    return "Default · Active"
                                if (def)
                                    return "Default"
                                if (act)
                                    return "Active"
                                return ""
                            }
                            font.pixelSize: 11
                            color: theme.textSecondary
                        }
                    }

                    StyledButton {
                        objectName: "switchProfileDialogButton_" + (profileCard.profileItem.id || "")
                        visible: !profileCard.profileItem.active
                        compact: true
                        text: "Switch"
                        onClicked: bridge.dispatch({
                            type: "switch_profile",
                            profile_id: profileCard.profileItem.id
                        })
                    }

                    StyledButton {
                        objectName: "renameProfileButton_" + (profileCard.profileItem.id || "")
                        compact: true
                        text: "Rename"
                        onClicked: {
                            dialog.renamingProfileId = profileCard.profileItem.id || ""
                            renameField.text = profileCard.profileItem.name || ""
                            renameField.forceActiveFocus()
                        }
                    }

                    StyledButton {
                        objectName: "archiveProfileButton_" + (profileCard.profileItem.id || "")
                        visible: !profileCard.profileItem.is_default
                        compact: true
                        text: "Archive"
                        onClicked: bridge.dispatch({
                            type: "archive_profile",
                            profile_id: profileCard.profileItem.id
                        })
                    }
                }

                RowLayout {
                    visible: profileCard.isRenaming
                    Layout.fillWidth: true
                    spacing: 8

                    StyledTextField {
                        id: renameField
                        objectName: profileCard.isRenaming
                                    ? ("renameProfileInput_" + (profileCard.profileItem.id || ""))
                                    : ""
                        Layout.fillWidth: true
                        hint: "Profile name"
                        onAccepted: {
                            if (text.trim().length > 0) {
                                bridge.dispatch({
                                    type: "rename_profile",
                                    profile_id: profileCard.profileItem.id,
                                    name: text
                                })
                                dialog.renamingProfileId = ""
                            }
                        }
                    }

                    StyledButton {
                        objectName: profileCard.isRenaming
                                    ? ("saveRenameProfileButton_" + (profileCard.profileItem.id || ""))
                                    : ""
                        compact: true
                        primary: true
                        enabled: renameField.text.trim().length > 0
                        text: "Save"
                        onClicked: {
                            bridge.dispatch({
                                type: "rename_profile",
                                profile_id: profileCard.profileItem.id,
                                name: renameField.text
                            })
                            dialog.renamingProfileId = ""
                        }
                    }

                    StyledButton {
                        compact: true
                        text: "Cancel"
                        onClicked: dialog.renamingProfileId = ""
                    }
                }
            }
        }

        CardRow {
            Layout.fillWidth: true

            Label {
                text: "Add profile"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                StyledTextField {
                    id: newProfileInput
                    objectName: "newProfileInput"
                    Layout.fillWidth: true
                    hint: "e.g. Mom, Leo, Max"
                    onTextEdited: bridge.dispatch({
                        type: "set_profile_draft",
                        name: text
                    })
                    onAccepted: {
                        if (text.trim().length > 0)
                            bridge.dispatch({ type: "add_profile", name: text })
                    }
                }

                StyledButton {
                    objectName: "addProfileButton"
                    primary: true
                    enabled: newProfileInput.text.trim().length > 0
                    text: "Add"
                    onClicked: bridge.dispatch({
                        type: "add_profile",
                        name: newProfileInput.text
                    })
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }

            StyledButton {
                objectName: "closeProfilesDialogButton"
                text: "Close"
                onClicked: bridge.dispatch({ type: "toggle_profiles_panel", open: false })
            }
        }
    }
}
