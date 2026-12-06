#include <QClipboard>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QGuiApplication>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QTemporaryDir>
#include <QtTest>

#include "bridge.h"
#include "theme.h"

namespace {

bool writeFile(const QString &path, const QByteArray &contents) {
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(contents) == contents.size();
}

int lineCount(const QString &path) {
    QFile file(path);
    return file.open(QIODevice::ReadOnly) ? file.readAll().count('\n') : 0;
}

QQuickItem *findItem(QQuickItem *from, const QString &name) {
    if (!from)
        return nullptr;
    for (auto *child : from->childItems()) {
        if (child->objectName() == name)
            return child;
        if (auto *found = findItem(child, name))
            return found;
    }
    return nullptr;
}

QList<QQuickItem *> findAllVisibleItems(QQuickItem *from, const QString &name) {
    QList<QQuickItem *> out;
    if (!from)
        return out;
    for (auto *child : from->childItems()) {
        if (child->objectName() == name && child->isVisible() && child->height() > 0)
            out.append(child);
        out.append(findAllVisibleItems(child, name));
    }
    return out;
}

QQuickItem *findButtonByText(QQuickItem *from, const QString &text) {
    if (!from)
        return nullptr;
    for (auto *child : from->childItems()) {
        if (child->inherits("QQuickAbstractButton")
            && child->property("text").toString() == text
            && child->isVisible() && child->width() > 0 && child->height() > 0) {
            return child;
        }
        if (auto *found = findButtonByText(child, text))
            return found;
    }
    return nullptr;
}

void clickItem(QQuickWindow *window, QQuickItem *target) {
    QTRY_VERIFY(target->isVisible() && target->width() > 0 && target->height() > 0);
    QTest::qWait(50);
    const QPointF center = target->mapToScene(QPointF(target->width() / 2.0, target->height() / 2.0));
    QTest::mouseClick(window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
}

QString fakeHyprctl(const QString &directory) {
    const QString command = directory + "/hyprctl";
    writeFile(command, "#!/bin/bash\necho >> '" + directory.toUtf8() + "/calls'\ncat '"
                           + directory.toUtf8() + "/response.json'\n");
    QFile::setPermissions(command, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
    return command;
}

} // namespace

class TaskRxUiTests : public QObject {
    Q_OBJECT

private slots:
    void initTestCase() { QQuickStyle::setStyle("Material"); }

    void themeFallsBack() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        QCOMPARE(theme.accent(), QColor("#FFD60A"));
        QCOMPARE(theme.accentForeground(), QColor("black"));
        QVERIFY(!theme.light());
        QCOMPARE(theme.radius(), 0);
    }

    void themeReadsLightAndDarkPalettesAndWatchesChanges() {
        QTemporaryDir dir;
        QVERIFY(QDir(dir.path()).mkpath("theme"));
        QVERIFY(writeFile(dir.path() + "/theme/colors.toml",
                          "mode = \"light\"\n"
                          "accent = \"#112233\"\n"
                          "bg = #fafafa # paper\n"
                          "foreground = '#202020'\n"
                          "color1 = \"#aa0000\"\n"));

        Theme theme(dir.path());
        QCOMPARE(theme.accent(), QColor("#112233"));
        QCOMPARE(theme.accentForeground(), QColor("white"));
        QCOMPARE(theme.background(), QColor("#fafafa"));
        QCOMPARE(theme.foreground(), QColor("#202020"));
        QCOMPARE(theme.colors().value("red").value<QColor>(), QColor("#aa0000"));
        QVERIFY(theme.light());

        QTest::qWait(50);
        // Live theme switch to a dark palette with light accent
        QVERIFY(writeFile(dir.path() + "/theme/colors.toml",
                          "mode = \"dark\"\n"
                          "accent = \"#8bcbb1\"\n"
                          "background = \"#142620\"\n"
                          "foreground = \"#dfede5\"\n"));
        QTRY_VERIFY_WITH_TIMEOUT(!theme.light(), 10000);
        QCOMPARE(theme.accent(), QColor("#8bcbb1"));
        QCOMPARE(theme.accentForeground(), QColor("black"));
        QCOMPARE(theme.background(), QColor("#142620"));
    }

    void themeFollowsHyprlandRoundingOnlyOnConfigReload() {
        QTemporaryDir dir, hypr;
        const QString command = fakeHyprctl(hypr.path());
        QVERIFY(writeFile(hypr.filePath("response.json"), "{\"int\":4}"));
        QLocalServer events;
        QVERIFY(events.listen(hypr.filePath("events.sock")));

        Theme theme(dir.path(), nullptr, command, events.fullServerName());
        QTRY_VERIFY(events.hasPendingConnections());
        QLocalSocket *hyprland = events.nextPendingConnection();
        QTRY_COMPARE(lineCount(hypr.filePath("calls")), 2);
        QTRY_COMPARE(theme.radius(), 4);

        QVERIFY(writeFile(hypr.filePath("response.json"), "{\"int\":10}"));
        QTest::qWait(250);
        QCOMPARE(lineCount(hypr.filePath("calls")), 2);
        hyprland->write("activewindow>>kitty,~\nconfigrel");
        hyprland->flush();
        QTest::qWait(100);
        QCOMPARE(lineCount(hypr.filePath("calls")), 2);
        hyprland->write("oaded>>\n");
        hyprland->flush();
        QTRY_COMPARE(theme.radius(), 10);
        QCOMPARE(lineCount(hypr.filePath("calls")), 3);
    }

    void bridgeLoadsAllFourteenScenes() {
        Bridge bridge;
        const QStringList expectedScenes = {
            "day",           "all",          "tasks",       "catch-up",
            "backlog",       "backlog-again", "backlog-time", "backlog-as-needed",
            "today-taken",   "notices",      "add",         "reminders",
            "signed-out",    "offline",
        };
        for (const QString &scene : expectedScenes) {
            QVERIFY2(bridge.scenes().contains(scene), qPrintable("Missing scene: " + scene));
            QVERIFY2(bridge.loadScene(scene), qPrintable("Failed to load scene: " + scene));
            QVERIFY(!bridge.rawSnapshotJson().isEmpty());
        }
    }

    void windowLoadsAllScreensAndShortcutsWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("signed-out"));

        QQmlApplicationEngine engine;
        QStringList warnings;
        connect(&engine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        engine.rootContext()->setContextProperty("theme", &theme);
        engine.rootContext()->setContextProperty("bridge", &bridge);
        engine.load(QUrl("qrc:/Main.qml"));
        QVERIFY(!engine.rootObjects().isEmpty());

        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        QVERIFY(window);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        // Signed-out email-code form checks contrast-safe accentForeground and email enablement
        auto *emailInput = findItem(window->contentItem(), "authEmailInput");
        QVERIFY(emailInput);
        QVERIFY(emailInput->isVisible());
        auto *sendCodeBtn = findItem(window->contentItem(), "sendCodeButton");
        QVERIFY(sendCodeBtn);
        QVERIFY(sendCodeBtn->isVisible());
        QVERIFY(!sendCodeBtn->isEnabled());
        QCOMPARE(sendCodeBtn->property("contentItem").value<QQuickItem *>()->property("color").value<QColor>(),
                 theme.accentForeground());

        bridge.dispatch({{"type", "set_auth_field"}, {"field", "email"}, {"value", "alex@example.com"}});
        QTRY_COMPARE(emailInput->property("text").toString(), QString("alex@example.com"));
        QTRY_VERIFY(sendCodeBtn->isEnabled());

        // Load day scene and check Medications + day pager + Show/Hide done + Recovery Key dialog
        QVERIFY(bridge.loadScene("day"));
        QTRY_COMPARE(bridge.phase(), QString("signed_in"));
        QTRY_COMPARE(bridge.screen(), QString("today"));
        QVERIFY(bridge.state().value("recovery_key").toString().startsWith("TRXK-"));

        auto *recoveryKeyBtn = findItem(window->contentItem(), "recoveryKeyButton");
        QVERIFY(recoveryKeyBtn);
        QVERIFY(recoveryKeyBtn->isVisible());
        clickItem(window, recoveryKeyBtn);
        auto *recoveryDialog = window->findChild<QObject *>("recoveryDialog");
        QVERIFY(recoveryDialog);
        QTRY_VERIFY(recoveryDialog->property("opened").toBool());
        auto *recoveryAccountLabel = recoveryDialog->findChild<QObject *>("recoveryAccountLabel");
        QVERIFY(recoveryAccountLabel);
        QVERIFY(recoveryAccountLabel->property("text").toString().contains("alex@example.com"));
        auto *recoveryKeyValue = recoveryDialog->findChild<QObject *>("recoveryKeyValue");
        QVERIFY(recoveryKeyValue);
        const QString expectedKey = recoveryKeyValue->property("text").toString();
        QVERIFY(expectedKey.startsWith("TRXK-"));
        auto *copyRecoveryBtn = recoveryDialog->findChild<QQuickItem *>("copyRecoveryKeyButton");
        QVERIFY(copyRecoveryBtn);
        clickItem(window, copyRecoveryBtn);
        auto *toastBar = findItem(window->contentItem(), "toastBar");
        QVERIFY(toastBar);
        QTRY_VERIFY(toastBar->isVisible());
        QCOMPARE(QGuiApplication::clipboard()->text(), expectedKey);
        bridge.dismissToast();
        QTRY_VERIFY(!toastBar->isVisible());
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!recoveryDialog->property("visible").toBool());

        auto *dayHeading = findItem(window->contentItem(), "dayHeading");
        QVERIFY(dayHeading);
        QCOMPARE(dayHeading->property("text").toString(), QString("Today"));

        auto *prevDayBtn = findItem(window->contentItem(), "previousDayButton");
        QVERIFY(prevDayBtn);
        clickItem(window, prevDayBtn);
        QTRY_COMPARE(dayHeading->property("text").toString(), QString("Yesterday"));
        auto *nextDayBtn = findItem(window->contentItem(), "nextDayButton");
        QVERIFY(nextDayBtn);
        QTRY_VERIFY(nextDayBtn->isVisible());
        clickItem(window, nextDayBtn);
        QTRY_COMPARE(dayHeading->property("text").toString(), QString("Today"));

        auto *hideDoneBtn = findItem(window->contentItem(), "hideDoneButton");
        QVERIFY(hideDoneBtn);
        QCOMPARE(hideDoneBtn->property("text").toString(), QString("Show done"));
        clickItem(window, hideDoneBtn);
        QTRY_COMPARE(hideDoneBtn->property("text").toString(), QString("Hide done"));

        // Scheduled medications sit at the top, above the rolled-up As-needed toggle at the bottom
        auto *firstScheduledCard = findItem(window->contentItem(), "scheduledMedCard");
        auto *asNeededToggle = findItem(window->contentItem(), "asNeededToggle");
        auto *asNeededToggleBtn = findItem(window->contentItem(), "asNeededToggleButton");
        QVERIFY(firstScheduledCard && asNeededToggle && asNeededToggleBtn);
        QTRY_VERIFY(firstScheduledCard->isVisible() && asNeededToggle->isVisible());
        QVERIFY(firstScheduledCard->mapToScene(QPointF(0, 0)).y() < asNeededToggle->mapToScene(QPointF(0, 0)).y());
        QCOMPARE(asNeededToggleBtn->property("text").toString(), QString("Show"));
        QVERIFY(findAllVisibleItems(window->contentItem(), "asNeededCard").isEmpty());
        clickItem(window, asNeededToggleBtn);
        QTRY_COMPARE(asNeededToggleBtn->property("text").toString(), QString("Hide"));
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "asNeededCard").size(), 1);
        clickItem(window, asNeededToggleBtn);
        QTRY_COMPARE(asNeededToggleBtn->property("text").toString(), QString("Show"));
        QTRY_VERIFY(findAllVisibleItems(window->contentItem(), "asNeededCard").isEmpty());

        // Clicking Take in headless mode emits a toast and can be dismissed
        QQuickItem *takeBtn = nullptr;
        QTRY_VERIFY((takeBtn = findButtonByText(window->contentItem(), "Take")) != nullptr);
        clickItem(window, takeBtn);
        QTRY_VERIFY(toastBar->isVisible());
        bridge.dismissToast();
        QTRY_VERIFY(!toastBar->isVisible());

        // Tasks tab + Reschedule dialog
        QVERIFY(bridge.loadScene("tasks"));
        QQuickItem *rescheduleBtn = nullptr;
        QTRY_VERIFY((rescheduleBtn = findButtonByText(window->contentItem(), "Reschedule")) != nullptr);
        clickItem(window, rescheduleBtn);
        auto *rescheduleDialog = window->findChild<QObject *>("rescheduleDialog");
        QVERIFY(rescheduleDialog);
        QTRY_VERIFY(rescheduleDialog->property("opened").toBool());
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!rescheduleDialog->property("visible").toBool());

        // Switch screens via keyboard shortcuts 2..6 and back to 1
        QTest::keyClick(window, Qt::Key_2);
        QTRY_COMPARE(bridge.screen(), QString("catch_up"));
        QTest::keyClick(window, Qt::Key_3);
        QTRY_COMPARE(bridge.screen(), QString("backlog"));
        QTest::keyClick(window, Qt::Key_4);
        QTRY_COMPARE(bridge.screen(), QString("proposals"));
        QTest::keyClick(window, Qt::Key_5);
        QTRY_COMPARE(bridge.screen(), QString("reminders"));

        // Reminders: pressing Stop once arms confirmation ("Stop for good?")
        QQuickItem *stopBtn = nullptr;
        QTRY_VERIFY((stopBtn = findButtonByText(window->contentItem(), "Stop")) != nullptr);
        clickItem(window, stopBtn);
        QTRY_VERIFY(findButtonByText(window->contentItem(), "Stop for good?") != nullptr);

        // Reminders: switching to Tasks tab defaults to Recurring filter (hides Backlog/One-time)
        auto *remTasksTab = findItem(window->contentItem(), "remindersTabTasks");
        QVERIFY(remTasksTab);
        clickItem(window, remTasksTab);
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("tab").toString(), QString("task"));
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("filter").toString(), QString("recurring"));
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "reminderCard").size(), 2);

        auto *backlogFilterBtn = findItem(window->contentItem(), "remindersFilter_backlog");
        QVERIFY(backlogFilterBtn);
        clickItem(window, backlogFilterBtn);
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("filter").toString(), QString("backlog"));
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "reminderCard").size(), 1);

        auto *remMedsTab = findItem(window->contentItem(), "remindersTabMedications");
        QVERIFY(remMedsTab);
        clickItem(window, remMedsTab);
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("tab").toString(), QString("medication"));
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "reminderCard").size(), 5);

        // Reminders: Edit button opens inline editor with full schedule picker, Escape closes it
        QQuickItem *editBtn = nullptr;
        QTRY_VERIFY((editBtn = findButtonByText(window->contentItem(), "Edit")) != nullptr);
        clickItem(window, editBtn);
        QQuickItem *reminderEditor = nullptr;
        QTRY_VERIFY((reminderEditor = findItem(window->contentItem(), "reminderEditor")) != nullptr);
        QTRY_VERIFY(reminderEditor->isVisible());
        QQuickItem *editOnceBtn = nullptr;
        QTRY_VERIFY((editOnceBtn = findButtonByText(reminderEditor, "Once")) != nullptr);
        clickItem(window, editOnceBtn);
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("editing").toMap()
                         .value("schedule").toMap().value("kind").toString(),
                     QString("once"));
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!reminderEditor->isVisible());
        QTRY_VERIFY(bridge.state().value("reminders").toMap().value("editing").isNull());

        QTest::keyClick(window, Qt::Key_6);
        QTRY_COMPARE(bridge.screen(), QString("add"));

        // Add form & schedule editor are immediately visible without typing a phrase first
        auto *addNameInput = findItem(window->contentItem(), "addNameInput");
        auto *addScheduleEditor = findItem(window->contentItem(), "addScheduleEditor");
        QVERIFY(addNameInput && addScheduleEditor);
        QTRY_VERIFY(addNameInput->isVisible());
        QTRY_VERIFY(addScheduleEditor->isVisible());

        // Switching to Task + Once updates the live schedule preview and allows saving
        auto *kindTaskBtn = findItem(window->contentItem(), "kindTaskButton");
        QVERIFY(kindTaskBtn);
        clickItem(window, kindTaskBtn);
        QQuickItem *addOnceBtn = nullptr;
        QTRY_VERIFY((addOnceBtn = findButtonByText(addScheduleEditor, "Once")) != nullptr);
        clickItem(window, addOnceBtn);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap().value("kind").toString(),
                     QString("once"));

        // Focus Add phrase input and confirm single-key shortcut '1' does NOT hijack typing
        auto *phraseInput = findItem(window->contentItem(), "phraseInput");
        QVERIFY(phraseInput);
        phraseInput->forceActiveFocus();
        QTRY_VERIFY(phraseInput->hasActiveFocus());
        QTest::keyClick(window, Qt::Key_1);
        QTest::qWait(50);
        QCOMPARE(bridge.screen(), QString("add"));

        // Live phrase parsing updates name and schedule preview
        bridge.dispatch({{"type", "parse_phrase"}, {"phrase", "Ibuprofen 200mg daily at 9am"}});
        QTRY_VERIFY(!addNameInput->property("text").toString().isEmpty());
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap().value("kind").toString(),
                     QString("daily"));

        // Press Escape to leave text input and switch back to Today with '1'
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!phraseInput->hasActiveFocus());
        QTest::keyClick(window, Qt::Key_1);
        QTRY_COMPARE(bridge.screen(), QString("today"));

        // Shortcuts overlay opens with '?' and closes with Escape
        auto *help = window->findChild<QObject *>("help");
        QVERIFY(help);
        QTest::keyClick(window, '?');
        QTRY_VERIFY(help->property("opened").toBool());
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!help->property("visible").toBool());

        // Offline scene shows offline banner and STILL allows immediate offline writes
        QVERIFY(bridge.loadScene("offline"));
        auto *offlineBanner = findItem(window->contentItem(), "offlineBanner");
        auto *offlineLabel = findItem(window->contentItem(), "offlineLabel");
        QVERIFY(offlineBanner);
        QVERIFY(offlineLabel);
        QTRY_VERIFY(offlineBanner->isVisible());
        QVERIFY(!bridge.connected());
        QCOMPARE(bridge.pendingCount(), 0);
        QVERIFY(offlineLabel->property("text").toString().contains("Offline"));

        QQuickItem *offlineTakeBtn = nullptr;
        QTRY_VERIFY((offlineTakeBtn = findButtonByText(window->contentItem(), "Take")) != nullptr);
        clickItem(window, offlineTakeBtn);
        QTRY_COMPARE(bridge.pendingCount(), 1);
        QTRY_VERIFY(offlineLabel->property("text").toString().contains("1 pending change will sync when reconnected"));
        QTRY_VERIFY(toastBar->isVisible());
        bridge.dismissToast();
        QTRY_VERIFY(!toastBar->isVisible());

        // Backlog inline timing scene renders timingEditor and switches variants
        QVERIFY(bridge.loadScene("backlog-time"));
        QQuickItem *timingEditor = nullptr;
        QTRY_VERIFY((timingEditor = findItem(window->contentItem(), "timingEditor")) != nullptr);
        QTRY_VERIFY(timingEditor->isVisible());
        QQuickItem *monthlyBtn = nullptr;
        QTRY_VERIFY((monthlyBtn = findButtonByText(timingEditor, "Monthly")) != nullptr);
        clickItem(window, monthlyBtn);
        QTRY_COMPARE(bridge.state().value("backlog").toMap().value("timing").toMap().value("kind").toString(),
                     QString("monthly"));

        // Escape closes open Backlog timing editor
        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!timingEditor->isVisible());
        QTRY_VERIFY(bridge.state().value("backlog").toMap().value("timing").isNull());

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void authViewRendersCodeAndRecoveryKeyStepWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;

        QQmlEngine engine;
        QStringList warnings;
        connect(&engine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        engine.rootContext()->setContextProperty("theme", &theme);
        engine.rootContext()->setContextProperty("bridge", &bridge);

        QQmlComponent component(&engine, QUrl("qrc:/AuthView.qml"));
        QVERIFY2(!component.isError(), qPrintable(component.errorString()));

        QQuickWindow window;
        window.resize(720, 600);
        auto *authView = qobject_cast<QQuickItem *>(component.create());
        QVERIFY(authView);
        authView->setParentItem(window.contentItem());
        authView->setWidth(720);
        authView->setHeight(600);
        authView->setProperty("phase", QString("SignedOut"));
        authView->setProperty("auth", QVariantMap{
            {"email", QString("alex@example.com")},
            {"code", QString("654321")},
            {"recovery_key", QString("")},
            {"code_sent", true},
            {"busy", false},
            {"problem", QString("")},
        });
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        auto *codeInput = findItem(window.contentItem(), "authCodeInput");
        auto *recoveryInput = findItem(window.contentItem(), "authRecoveryKeyInput");
        auto *recoveryHint = findItem(window.contentItem(), "recoveryKeyHint");
        auto *verifyBtn = findItem(window.contentItem(), "verifyCodeButton");
        auto *changeEmailBtn = findItem(window.contentItem(), "changeEmailButton");
        auto *emailInput = findItem(window.contentItem(), "authEmailInput");

        QVERIFY(codeInput && recoveryInput && recoveryHint && verifyBtn && changeEmailBtn && emailInput);
        QTRY_VERIFY(!emailInput->isVisible());
        QTRY_VERIFY(codeInput->isVisible());
        QTRY_VERIFY(recoveryInput->isVisible());
        QTRY_VERIFY(recoveryHint->isVisible());
        QVERIFY(recoveryHint->property("text").toString().contains("Recovery Key"));
        QTRY_VERIFY(verifyBtn->isVisible());
        QVERIFY(verifyBtn->isEnabled());
        QCOMPARE(verifyBtn->property("contentItem").value<QQuickItem *>()->property("color").value<QColor>(),
                 theme.accentForeground());
        QTRY_VERIFY(changeEmailBtn->isVisible());

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void todayViewOrdersScheduledInlineBatchAndRolledUpAsNeeded() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;

        QQmlEngine engine;
        QStringList warnings;
        connect(&engine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        engine.rootContext()->setContextProperty("theme", &theme);
        engine.rootContext()->setContextProperty("bridge", &bridge);

        QQmlComponent component(&engine, QUrl("qrc:/TodayView.qml"));
        QVERIFY2(!component.isError(), qPrintable(component.errorString()));

        QQuickWindow window;
        window.resize(840, 720);
        auto *todayView = qobject_cast<QQuickItem *>(component.create());
        QVERIFY(todayView);
        todayView->setParentItem(window.contentItem());
        todayView->setWidth(840);

        const QVariantList medications = {
            QVariantMap{
                {"key", "row-r1-1000"},
                {"reminder_id", "r1"},
                {"name", "Vitamin D"},
                {"dosage", "1000 IU"},
                {"scheduled_time_ms", 1000},
                {"time_text", "9:00 AM"},
                {"status_text", "Due"},
                {"status_tone", "neutral"},
                {"is_next", true},
                {"answerable", true},
                {"undoable", false},
                {"in_flight", false},
                {"take_label", "Take"},
            },
            QVariantMap{
                {"key", "row-r2-2000"},
                {"reminder_id", "r2"},
                {"name", "Aspirin"},
                {"dosage", "81 mg"},
                {"scheduled_time_ms", 2000},
                {"time_text", "12:00 PM"},
                {"status_text", "Due"},
                {"status_tone", "neutral"},
                {"is_next", false},
                {"answerable", true},
                {"undoable", false},
                {"in_flight", false},
                {"take_label", "Take"},
            },
            QVariantMap{
                {"key", "row-r3-2000"},
                {"reminder_id", "r3"},
                {"name", "Zinc"},
                {"dosage", "50 mg"},
                {"scheduled_time_ms", 2000},
                {"time_text", "12:00 PM"},
                {"status_text", "Due"},
                {"status_tone", "neutral"},
                {"is_next", false},
                {"answerable", true},
                {"undoable", false},
                {"in_flight", false},
                {"take_label", "Take"},
            },
        };
        const QVariantList batchSlots = {
            QVariantMap{
                {"scheduled_time_ms", 2000},
                {"time_text", "12:00 PM"},
                {"title", "2 doses due"},
                {"body", "Aspirin, Zinc"},
                {"count", 2},
                {"in_flight", false},
            },
        };
        const QVariantList asNeeded = {
            QVariantMap{
                {"reminder_id", "r4"},
                {"name", "Ibuprofen"},
                {"dosage", "200 mg"},
                {"ready", true},
                {"status_text", "Ready"},
                {"in_flight", false},
                {"take_label", "Take now"},
                {"confirm_again", false},
                {"can_undo_recent", false},
            },
        };

        todayView->setProperty("today", QVariantMap{
            {"tab", "medication"},
            {"day_offset", 0},
            {"day_heading", "Today"},
            {"can_go_next_day", false},
            {"hide_done", true},
            {"as_needed_expanded", false},
            {"medications", medications},
            {"batch_slots", batchSlots},
            {"as_needed", asNeeded},
        });
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        QTest::qWait(50);

        const auto medCards = findAllVisibleItems(window.contentItem(), "scheduledMedCard");
        const auto batchCards = findAllVisibleItems(window.contentItem(), "batchSlotCard");
        auto *asNeededToggle = findItem(window.contentItem(), "asNeededToggle");
        QCOMPARE(medCards.size(), 3);
        QCOMPARE(batchCards.size(), 1);
        QVERIFY(asNeededToggle && asNeededToggle->isVisible());
        QVERIFY(findAllVisibleItems(window.contentItem(), "asNeededCard").isEmpty());

        const qreal yMed0 = medCards[0]->mapToScene(QPointF(0, 0)).y();
        const qreal yBatch = batchCards[0]->mapToScene(QPointF(0, 0)).y();
        const qreal yMed1 = medCards[1]->mapToScene(QPointF(0, 0)).y();
        const qreal yMed2 = medCards[2]->mapToScene(QPointF(0, 0)).y();
        const qreal yAsNeeded = asNeededToggle->mapToScene(QPointF(0, 0)).y();

        // Chronological: 9:00 AM med -> inline 12:00 PM batch card -> 12:00 PM meds -> rolled-up As needed at bottom
        QVERIFY2(yMed0 < yBatch, "Earlier scheduled med must sit above later inline batch slot");
        QVERIFY2(yBatch < yMed1, "Inline batch slot must sit right above its first dose");
        QVERIFY2(yMed1 < yMed2, "Batch doses must stay in order");
        QVERIFY2(yMed2 < yAsNeeded, "As-needed toggle must sit below all scheduled medications");

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }
};

QTEST_MAIN(TaskRxUiTests)
#include "ui_tests.moc"
