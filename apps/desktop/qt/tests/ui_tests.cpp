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
        window->resize(920, 960);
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

        QQmlApplicationEngine engine;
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

        QQmlApplicationEngine engine;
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
                {"key", "batch-2000-default"},
                {"scheduled_time_ms", 2000},
                {"batch_group", QVariant()},
                {"time_text", "12:00 PM"},
                {"title", "2 doses due"},
                {"body", "Aspirin, Zinc"},
                {"count", 2},
                {"in_flight", false},
                {"rows", QVariantList{
                    QVariantMap{{"reminder_id", "r2"}, {"scheduled_time_ms", 2000}, {"name", "Aspirin"}},
                    QVariantMap{{"reminder_id", "r3"}, {"scheduled_time_ms", 2000}, {"name", "Zinc"}},
                }},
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

    void cycleAndPhasedScheduleEditorCreatesRegimensWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("day"));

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
        window->resize(920, 960);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        // Switch to Add screen and select Cycle.
        QTest::keyClick(window, Qt::Key_6);
        QTRY_COMPARE(bridge.screen(), QString("add"));
        auto *addScheduleEditor = findItem(window->contentItem(), "addScheduleEditor");
        QVERIFY(addScheduleEditor);

        QQuickItem *cycleBtn = nullptr;
        QTRY_VERIFY((cycleBtn = findButtonByText(addScheduleEditor, "Cycle")) != nullptr);
        clickItem(window, cycleBtn);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap().value("kind").toString(),
                     QString("cycle"));

        auto *startDateField = findItem(addScheduleEditor, "addScheduleEditor_startDate");
        auto *activeDaysField = findItem(addScheduleEditor, "addScheduleEditor_activeDays");
        auto *offDaysField = findItem(addScheduleEditor, "addScheduleEditor_offDays");
        auto *cycleDoseField = findItem(addScheduleEditor, "addScheduleEditor_cycleDoseUnits");
        QVERIFY(startDateField && activeDaysField && offDaysField && cycleDoseField);
        QTRY_VERIFY(startDateField->isVisible() && activeDaysField->isVisible()
                    && offDaysField->isVisible() && cycleDoseField->isVisible());

        // Switch to Phased and add/remove stages.
        QQuickItem *phasedBtn = nullptr;
        QTRY_VERIFY((phasedBtn = findButtonByText(addScheduleEditor, "Phased")) != nullptr);
        clickItem(window, phasedBtn);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap().value("kind").toString(),
                     QString("phased"));

        auto *addPhaseBtn = findItem(addScheduleEditor, "addScheduleEditor_addPhase");
        QVERIFY(addPhaseBtn);
        clickItem(window, addPhaseBtn);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap()
                         .value("phases").toList().size(),
                     2);

        auto *phase1Times = findItem(addScheduleEditor, "addScheduleEditor_phaseTimes_1");
        auto *removePhase1 = findItem(addScheduleEditor, "addScheduleEditor_removePhase_1");
        QVERIFY(phase1Times && removePhase1);
        QTRY_VERIFY(phase1Times->isVisible() && removePhase1->isVisible());

        // Make stage 1 a rest stage via bridge/input, then verify Remove reduces stages back to 1.
        bridge.dispatch({
            {"type", "set_phase_field"},
            {"target", "add"},
            {"index", 1},
            {"field", "times"},
            {"value", ""},
        });
        QTRY_COMPARE(phase1Times->property("text").toString(), QString(""));
        clickItem(window, removePhase1);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("schedule").toMap()
                         .value("phases").toList().size(),
                     1);

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void remindersViewCourseCompletedAndSupplyCheckPanelWorkWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("reminders"));

        QQmlApplicationEngine engine;
        QStringList warnings;
        connect(&engine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        engine.rootContext()->setContextProperty("theme", &theme);
        engine.rootContext()->setContextProperty("bridge", &bridge);

        // 1. Test live Bridge Supply Check toggle + presets on Main.qml -> Reminders.
        engine.load(QUrl("qrc:/Main.qml"));
        QVERIFY(!engine.rootObjects().isEmpty());
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        QVERIFY(window);
        window->resize(920, 960);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        auto *supplyToggle = findItem(window->contentItem(), "supplyCheckToggleButton");
        auto *supplyPanel = findItem(window->contentItem(), "supplyCheckPanel");
        QVERIFY(supplyToggle && supplyPanel);
        QVERIFY(supplyToggle->isVisible());
        QVERIFY(!supplyPanel->isVisible());

        clickItem(window, supplyToggle);
        QTRY_VERIFY(supplyPanel->isVisible());
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("supply_check").toMap()
                         .value("days").toInt(),
                     7);

        auto *preset14 = findItem(window->contentItem(), "supplyPreset14d");
        auto *daysInput = findItem(window->contentItem(), "supplyCheckDaysInput");
        QVERIFY(preset14 && daysInput);
        clickItem(window, preset14);
        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("supply_check").toMap()
                         .value("days").toInt(),
                     14);
        QTRY_COMPARE(daysInput->property("text").toString(), QString("14"));
        QVERIFY(findAllVisibleItems(window->contentItem(), "supplyCheckItem").size() >= 1);

        // 2. Test Course completed badge styling & Supply check shortfall badges in RemindersView component.
        QQmlComponent component(&engine, QUrl("qrc:/RemindersView.qml"));
        QVERIFY2(!component.isError(), qPrintable(component.errorString()));

        QQuickWindow compWin;
        compWin.resize(840, 720);
        auto *remindersView = qobject_cast<QQuickItem *>(component.create());
        QVERIFY(remindersView);
        remindersView->setParentItem(compWin.contentItem());
        remindersView->setWidth(840);

        const QVariantList items = {
            QVariantMap{
                {"key", "reminder-p1"},
                {"id", "p1"},
                {"name", "Prednisone Taper"},
                {"title", "Prednisone Taper · 10mg"},
                {"kind", "medication"},
                {"schedule_text", "Phased (15d): 5d 3 units -> 5d 2 units -> 5d 1 unit"},
                {"phase", "course_completed"},
                {"phase_text", "Course completed"},
                {"paused", false},
                {"editing", false},
                {"in_flight", false},
                {"confirm_stop", false},
                {"actions", QVariantList{QVariantMap{{"action", "stop"}, {"label", "Stop"}, {"confirming", false}}}},
            },
        };
        const QVariantList supplyItems = {
            QVariantMap{
                {"key", "supply-m1"},
                {"reminder_id", "m1"},
                {"name", "Aspirin"},
                {"dosage", "81mg"},
                {"occurrence_count", 14},
                {"occurrences_text", "14 occurrences"},
                {"units_needed", 14.0},
                {"units_needed_text", "14 units needed"},
                {"pills_remaining", 30.0},
                {"on_hand_text", "30 on hand"},
                {"shortfall_units", 0.0},
                {"status_text", "Enough"},
                {"status_tone", "success"},
            },
            QVariantMap{
                {"key", "supply-m2"},
                {"reminder_id", "m2"},
                {"name", "Prednisone"},
                {"dosage", "10mg"},
                {"occurrence_count", 14},
                {"occurrences_text", "14 occurrences"},
                {"units_needed", 28.0},
                {"units_needed_text", "28 units needed"},
                {"pills_remaining", 10.0},
                {"on_hand_text", "10 on hand"},
                {"shortfall_units", 18.0},
                {"status_text", "Short 18"},
                {"status_tone", "danger"},
            },
            QVariantMap{
                {"key", "supply-m3"},
                {"reminder_id", "m3"},
                {"name", "Vitamin C"},
                {"occurrences_text", "14 occurrences"},
                {"units_needed", 14.0},
                {"units_needed_text", "14 units needed"},
                {"on_hand_text", "Supply not tracked"},
                {"status_text", "Not tracked"},
                {"status_tone", "neutral"},
            },
        };
        remindersView->setProperty("reminders", QVariantMap{
            {"tab", "medication"},
            {"filter", "all"},
            {"filters", QVariantList{}},
            {"items", items},
            {"supply_check", QVariantMap{
                {"open", true},
                {"days_text", "14"},
                {"days", 14},
                {"days_valid", true},
                {"items", supplyItems},
            }},
        });
        compWin.show();
        QVERIFY(QTest::qWaitForWindowExposed(&compWin));
        QTest::qWait(50);

        auto *phaseLabel = findItem(compWin.contentItem(), "reminderPhaseLabel");
        QVERIFY(phaseLabel && phaseLabel->isVisible());
        QCOMPARE(phaseLabel->property("text").toString(), QString("Course completed"));
        QCOMPARE(phaseLabel->property("color").value<QColor>(), theme.success());

        const auto badges = findAllVisibleItems(compWin.contentItem(), "supplyCheckBadge");
        QCOMPARE(badges.size(), 3);
        QCOMPARE(badges[0]->property("text").toString(), QString("Enough"));
        QCOMPARE(badges[0]->property("color").value<QColor>(), theme.success());
        QCOMPARE(badges[1]->property("text").toString(), QString("Short 18"));
        QCOMPARE(badges[1]->property("color").value<QColor>(), theme.danger());
        QCOMPARE(badges[2]->property("text").toString(), QString("Not tracked"));
        QCOMPARE(badges[2]->property("color").value<QColor>(), theme.textSecondary());

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void todayViewCustomDoseOverrideAndDoseLabelsWorkWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("day"));

        QQmlApplicationEngine engine;
        QStringList warnings;
        connect(&engine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        engine.rootContext()->setContextProperty("theme", &theme);
        engine.rootContext()->setContextProperty("bridge", &bridge);

        // 1. Component check for scheduled dose_text and completed units_consumed label + validation.
        QQmlComponent component(&engine, QUrl("qrc:/TodayView.qml"));
        QVERIFY2(!component.isError(), qPrintable(component.errorString()));

        QQuickWindow compWin;
        compWin.resize(840, 720);
        auto *todayView = qobject_cast<QQuickItem *>(component.create());
        QVERIFY(todayView);
        todayView->setParentItem(compWin.contentItem());
        todayView->setWidth(840);

        const QVariantList medications = {
            QVariantMap{
                {"key", "row-r1-1000"},
                {"reminder_id", "r1"},
                {"name", "Prednisone Taper"},
                {"dosage", "10 mg"},
                {"scheduled_time_ms", 1000},
                {"time_text", "9:00 AM"},
                {"status", "pending"},
                {"status_text", "Due"},
                {"status_tone", "neutral"},
                {"is_next", true},
                {"answerable", true},
                {"undoable", false},
                {"in_flight", false},
                {"take_label", "Take"},
                {"dose_units", 3.0},
                {"dose_text", "Dose: 3 units"},
            },
            QVariantMap{
                {"key", "row-r2-2000"},
                {"reminder_id", "r2"},
                {"name", "Vitamin D"},
                {"dosage", "1000 IU"},
                {"scheduled_time_ms", 2000},
                {"time_text", "10:00 AM"},
                {"status", "completed"},
                {"status_text", "Taken"},
                {"status_tone", "success"},
                {"is_next", false},
                {"answerable", false},
                {"undoable", true},
                {"in_flight", false},
                {"take_label", "Take"},
                {"dose_units", 1.5},
                {"units_consumed", 1.5},
                {"dose_text", "1.5 units taken"},
            },
        };
        todayView->setProperty("today", QVariantMap{
            {"tab", "medication"},
            {"day_offset", 0},
            {"day_heading", "Today"},
            {"can_go_next_day", false},
            {"hide_done", false},
            {"as_needed_expanded", false},
            {"medications", medications},
            {"batch_slots", QVariantList{}},
            {"as_needed", QVariantList{}},
        });
        compWin.show();
        QVERIFY(QTest::qWaitForWindowExposed(&compWin));
        QTest::qWait(50);

        const auto doseLabels = findAllVisibleItems(compWin.contentItem(), "medDoseText");
        QCOMPARE(doseLabels.size(), 2);
        QCOMPARE(doseLabels[0]->property("text").toString(), QString("Dose: 3 units"));
        QCOMPARE(doseLabels[1]->property("text").toString(), QString("1.5 units taken"));
        QCOMPARE(doseLabels[1]->property("color").value<QColor>(), theme.success());

        QQuickItem *doseBtn = nullptr;
        QTRY_VERIFY((doseBtn = findButtonByText(compWin.contentItem(), "Dose…")) != nullptr);
        clickItem(&compWin, doseBtn);

        auto *customDoseInput = findItem(compWin.contentItem(), "customDoseInput");
        auto *takeCustomBtn = findItem(compWin.contentItem(), "takeCustomDoseButton");
        QVERIFY(customDoseInput && takeCustomBtn);
        QTRY_VERIFY(customDoseInput->isVisible() && takeCustomBtn->isVisible());
        QCOMPARE(customDoseInput->property("text").toString(), QString("3"));
        QVERIFY(takeCustomBtn->isEnabled());

        customDoseInput->setProperty("text", QString("0"));
        QTRY_VERIFY(!takeCustomBtn->isEnabled());
        customDoseInput->setProperty("text", QString("2.5"));
        QTRY_VERIFY(takeCustomBtn->isEnabled());

        // 2. End-to-end custom dose log via Main.qml + Bridge on "day" scene.
        QQmlApplicationEngine mainEngine;
        connect(&mainEngine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        mainEngine.rootContext()->setContextProperty("theme", &theme);
        mainEngine.rootContext()->setContextProperty("bridge", &bridge);
        mainEngine.load(QUrl("qrc:/Main.qml"));
        QVERIFY(!mainEngine.rootObjects().isEmpty());
        auto *mainWin = qobject_cast<QQuickWindow *>(mainEngine.rootObjects().first());
        QVERIFY(mainWin);
        QVERIFY(QTest::qWaitForWindowExposed(mainWin));
        mainWin->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(mainWin));

        QQuickItem *liveDoseBtn = nullptr;
        QTRY_VERIFY((liveDoseBtn = findButtonByText(mainWin->contentItem(), "Dose…")) != nullptr);
        clickItem(mainWin, liveDoseBtn);
        auto *liveInput = findItem(mainWin->contentItem(), "customDoseInput");
        auto *liveLogBtn = findItem(mainWin->contentItem(), "takeCustomDoseButton");
        QVERIFY(liveInput && liveLogBtn);
        liveInput->setProperty("text", QString("1.5"));
        QTRY_VERIFY(liveLogBtn->isEnabled());
        clickItem(mainWin, liveLogBtn);

        auto *toastBar = findItem(mainWin->contentItem(), "toastBar");
        QVERIFY(toastBar);
        QTRY_VERIFY(toastBar->isVisible());
        QVERIFY(bridge.state().value("toast").toMap().value("text").toString().contains("1.5 units"));

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void multiProfileDialogSwitcherAndIsolationWorkWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("day"));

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
        window->resize(1040, 1320);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        // 1. Single-profile default: Profiles button visible, switcher bar and Add profile selector hidden.
        auto *profilesBtn = findItem(window->contentItem(), "profilesButton");
        auto *switcherBar = findItem(window->contentItem(), "profileSwitcherBar");
        QVERIFY(profilesBtn && profilesBtn->isVisible());
        QVERIFY(switcherBar && !switcherBar->isVisible());

        bridge.switchScreen("add");
        auto *addProfileSelector = findItem(window->contentItem(), "addProfileSelector");
        QVERIFY(addProfileSelector && !addProfileSelector->isVisible());
        bridge.switchScreen("today");

        // 2. Open Profiles dialog, verify self cannot be archived, add "Mom", rename "self" -> "Alex".
        clickItem(window, profilesBtn);
        auto *profilesDialog = window->findChild<QObject *>("profilesDialog");
        QVERIFY(profilesDialog);
        QTRY_VERIFY(profilesDialog->property("opened").toBool());
        auto *dialogRoot = profilesDialog->property("contentItem").value<QQuickItem *>();
        QVERIFY(dialogRoot);

        auto *archiveSelfBtn = findItem(dialogRoot, "archiveProfileButton_self");
        QVERIFY(archiveSelfBtn && !archiveSelfBtn->isVisible());

        auto *newProfileInput = findItem(dialogRoot, "newProfileInput");
        auto *addProfileBtn = findItem(dialogRoot, "addProfileButton");
        QVERIFY(newProfileInput && addProfileBtn);
        newProfileInput->setProperty("text", QString("Mom"));
        QTRY_VERIFY(addProfileBtn->isEnabled());
        clickItem(window, addProfileBtn);

        QTRY_VERIFY(bridge.state().value("profiles").toMap().value("multi_profile").toBool());
        QTRY_VERIFY(switcherBar->isVisible());

        const QVariantList items = bridge.state().value("profiles").toMap().value("items").toList();
        QCOMPARE(items.size(), 2);
        QString momId;
        for (const QVariant &item : items) {
            const QVariantMap m = item.toMap();
            if (m.value("name").toString() == "Mom")
                momId = m.value("id").toString();
        }
        QVERIFY(!momId.isEmpty());

        auto *renameSelfBtn = findItem(dialogRoot, "renameProfileButton_self");
        QVERIFY(renameSelfBtn);
        clickItem(window, renameSelfBtn);
        auto *renameInput = findItem(dialogRoot, "renameProfileInput_self");
        auto *saveRenameBtn = findItem(dialogRoot, "saveRenameProfileButton_self");
        QVERIFY(renameInput && saveRenameBtn);
        renameInput->setProperty("text", QString("Alex"));
        QTRY_VERIFY(saveRenameBtn->isEnabled());
        clickItem(window, saveRenameBtn);

        auto *alexPill = findItem(window->contentItem(), "profilePill_self");
        auto *momPill = findItem(window->contentItem(), "profilePill_" + momId);
        QVERIFY(alexPill && momPill);
        QTRY_COMPARE(alexPill->property("text").toString(), QString("Alex"));
        QTRY_COMPARE(momPill->property("text").toString(), QString("Mom"));

        auto *closeDialogBtn = findItem(dialogRoot, "closeProfilesDialogButton");
        QVERIFY(closeDialogBtn);
        clickItem(window, closeDialogBtn);
        QTRY_VERIFY(!profilesDialog->property("visible").toBool());
        QTRY_VERIFY(!bridge.state().value("profiles").toMap().value("panel_open").toBool());

        // 3. Switch to Mom via quick pill, verify isolated Today, add a med for Mom, and check Edit label.
        momPill = findItem(window->contentItem(), "profilePill_" + momId);
        QVERIFY(momPill);
        clickItem(window, momPill);
        QTRY_COMPARE(bridge.state().value("profiles").toMap().value("active_profile_id").toString(), momId);
        QTRY_COMPARE(bridge.state().value("today").toMap().value("tab").toString(), QString("task"));
        auto *tasksEmpty = findItem(window->contentItem(), "tasksEmpty");
        QVERIFY(tasksEmpty && tasksEmpty->isVisible());

        auto *tabMeds = findItem(window->contentItem(), "tabMedications");
        QVERIFY(tabMeds);
        clickItem(window, tabMeds);
        auto *medsEmpty = findItem(window->contentItem(), "medicationsEmpty");
        QVERIFY(medsEmpty);
        QTRY_VERIFY(medsEmpty->isVisible());

        bridge.switchScreen("add");
        QTRY_VERIFY(addProfileSelector->isVisible());
        auto *nameInput = findItem(window->contentItem(), "addNameInput");
        QVERIFY(nameInput);
        nameInput->setProperty("text", QString("Atorvastatin"));
        bridge.dispatch({{"type", "set_add_field"}, {"field", "name"}, {"value", "Atorvastatin"}});
        bridge.dispatch({{"type", "set_add_schedule_field"}, {"field", "times"}, {"value", "3:00 PM"}});
        auto *saveAddBtn = findItem(window->contentItem(), "saveAddButton");
        QVERIFY(saveAddBtn);
        QTRY_VERIFY(saveAddBtn->isVisible());
        clickItem(window, saveAddBtn);

        QTRY_COMPARE(bridge.screen(), QString("today"));
        QTRY_COMPARE(bridge.state().value("today").toMap().value("medications").toList().size(), 1);

        bridge.switchScreen("reminders");
        QQuickItem *editBtn = nullptr;
        QTRY_VERIFY((editBtn = findButtonByText(window->contentItem(), "Edit")) != nullptr);
        clickItem(window, editBtn);
        auto *editProfileLabel = findItem(window->contentItem(), "editProfileLabel");
        QVERIFY(editProfileLabel);
        QTRY_VERIFY(editProfileLabel->isVisible());
        QCOMPARE(editProfileLabel->property("text").toString(), QString("Profile: Mom"));

        // Switch back to Alex and confirm Mom's medication is not in Alex's Reminders.
        alexPill = findItem(window->contentItem(), "profilePill_self");
        QVERIFY(alexPill);
        clickItem(window, alexPill);
        QTRY_COMPARE(bridge.state().value("profiles").toMap().value("active_profile_id").toString(), QString("self"));
        const QVariantList alexReminders = bridge.state().value("reminders").toMap().value("items").toList();
        for (const QVariant &r : alexReminders) {
            QVERIFY(r.toMap().value("name").toString() != "Atorvastatin");
        }

        // 4. Switch back to Mom, open Profiles dialog, archive Mom -> falls back to Alex & single-profile UI.
        momPill = findItem(window->contentItem(), "profilePill_" + momId);
        QVERIFY(momPill);
        clickItem(window, momPill);
        QTRY_COMPARE(bridge.state().value("profiles").toMap().value("active_profile_id").toString(), momId);
        clickItem(window, profilesBtn);
        QTRY_VERIFY(profilesDialog->property("visible").toBool());
        auto *archiveMomBtn = findItem(dialogRoot, "archiveProfileButton_" + momId);
        QVERIFY(archiveMomBtn && archiveMomBtn->isVisible());
        clickItem(window, archiveMomBtn);

        QTRY_COMPARE(bridge.state().value("profiles").toMap().value("active_profile_id").toString(), QString("self"));
        QTRY_VERIFY(!bridge.state().value("profiles").toMap().value("multi_profile").toBool());
        QTRY_VERIFY(!switcherBar->isVisible());

        QTest::keyClick(window, Qt::Key_Escape);
        QTRY_VERIFY(!profilesDialog->property("visible").toBool());

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void phase4TimezoneSpacingSplitBatchesAndPlansWorkWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("day"));

        QStringList warnings;

        // 1. Standalone TodayView test: two split batch_slots at the same timestamp render
        // separately even when rows are interleaved, plus fixed-zone chip and non-clinical wait text.
        QQmlEngine compEngine;
        connect(&compEngine, &QQmlEngine::warnings, this, [&](const QList<QQmlError> &errors) {
            for (const auto &error : errors)
                warnings << error.toString();
        });
        compEngine.rootContext()->setContextProperty("theme", &theme);
        compEngine.rootContext()->setContextProperty("bridge", &bridge);
        QQmlComponent todayComp(&compEngine, QUrl("qrc:/TodayView.qml"));
        QVERIFY2(todayComp.status() == QQmlComponent::Ready, qPrintable(todayComp.errorString()));
        std::unique_ptr<QObject> todayObj(todayComp.create());
        auto *todayView = qobject_cast<QQuickItem *>(todayObj.get());
        QVERIFY(todayView);

        QQuickWindow compWin;
        compWin.resize(900, 760);
        todayView->setParentItem(compWin.contentItem());
        todayView->setWidth(860);

        const QVariantList medications = {
            QVariantMap{
                {"key", "row-m1-1000"}, {"reminder_id", "m1"}, {"name", "Aspirin"},
                {"scheduled_time_ms", 1000}, {"time_text", "8:00 AM"}, {"status", "pending"},
                {"status_text", "Due"}, {"status_tone", "neutral"}, {"is_next", true},
                {"answerable", true}, {"undoable", false}, {"in_flight", false}, {"take_label", "Take"},
            },
            QVariantMap{
                {"key", "row-m3-1000"}, {"reminder_id", "m3"}, {"name", "Calcium"},
                {"scheduled_time_ms", 1000}, {"time_text", "8:00 AM"}, {"status", "pending"},
                {"status_text", "Due"}, {"status_tone", "neutral"}, {"is_next", false},
                {"answerable", true}, {"undoable", false}, {"in_flight", false}, {"take_label", "Take"},
                {"spacing_wait_text", "Spacing rule: wait until 12:00 PM (4 hours after Levothyroxine)"},
            },
            QVariantMap{
                {"key", "row-m2-1000"}, {"reminder_id", "m2"}, {"name", "Levothyroxine"},
                {"scheduled_time_ms", 1000}, {"time_text", "8:00 AM"}, {"status", "pending"},
                {"status_text", "Due"}, {"status_tone", "neutral"}, {"is_next", false},
                {"answerable", true}, {"undoable", false}, {"in_flight", false}, {"take_label", "Take"},
                {"timezone_label", "America/New_York"},
            },
            QVariantMap{
                {"key", "row-m4-1000"}, {"reminder_id", "m4"}, {"name", "Vitamin D"},
                {"scheduled_time_ms", 1000}, {"time_text", "8:00 AM"}, {"status", "pending"},
                {"status_text", "Due"}, {"status_tone", "neutral"}, {"is_next", false},
                {"answerable", true}, {"undoable", false}, {"in_flight", false}, {"take_label", "Take"},
            },
        };
        const QVariantList splitSlots = {
            QVariantMap{
                {"key", "batch-1000-default"},
                {"scheduled_time_ms", 1000},
                {"batch_group", QVariant()},
                {"time_text", "8:00 AM"},
                {"title", "2 doses due"},
                {"body", "Aspirin, Levothyroxine"},
                {"count", 2},
                {"in_flight", false},
                {"rows", QVariantList{
                    QVariantMap{{"reminder_id", "m1"}, {"scheduled_time_ms", 1000}, {"name", "Aspirin"}},
                    QVariantMap{{"reminder_id", "m2"}, {"scheduled_time_ms", 1000}, {"name", "Levothyroxine"}},
                }},
            },
            QVariantMap{
                {"key", "batch-1000-g1"},
                {"scheduled_time_ms", 1000},
                {"batch_group", "g1"},
                {"time_text", "8:00 AM"},
                {"title", "2 doses due"},
                {"body", "Calcium, Vitamin D"},
                {"count", 2},
                {"in_flight", false},
                {"rows", QVariantList{
                    QVariantMap{{"reminder_id", "m3"}, {"scheduled_time_ms", 1000}, {"name", "Calcium"}},
                    QVariantMap{{"reminder_id", "m4"}, {"scheduled_time_ms", 1000}, {"name", "Vitamin D"}},
                }},
            },
        };
        todayView->setProperty("today", QVariantMap{
            {"tab", "medication"},
            {"day_offset", 0},
            {"day_heading", "Today"},
            {"can_go_next_day", false},
            {"hide_done", false},
            {"as_needed_expanded", false},
            {"medications", medications},
            {"batch_slots", splitSlots},
            {"as_needed", QVariantList{}},
        });
        compWin.show();
        QVERIFY(QTest::qWaitForWindowExposed(&compWin));
        QTest::qWait(50);

        const auto batchCards = findAllVisibleItems(compWin.contentItem(), "batchSlotCard");
        QCOMPARE(batchCards.size(), 2);
        const auto tzChips = findAllVisibleItems(compWin.contentItem(), "rowTimezoneChip");
        QCOMPARE(tzChips.size(), 1);
        QCOMPARE(tzChips[0]->property("text").toString(), QString("Fixed TZ: America/New_York"));
        const auto spacingWaits = findAllVisibleItems(compWin.contentItem(), "rowSpacingWait");
        QCOMPARE(spacingWaits.size(), 1);
        QVERIFY(spacingWaits[0]->property("text").toString().contains("Spacing rule: wait until 12:00 PM"));

        // 2. End-to-end Main.qml test: TimezonePolicy in Add/Reminders, SpacingRulesDialog,
        // PlansDialog anchor shift, and separated Plan Proposals approval in ProposalsView.
        QQmlApplicationEngine engine;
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
        window->resize(1040, 1320);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        // 2a. Add a FixedZone medication in AddView.
        bridge.switchScreen("add");
        auto *addTzFixedBtn = findItem(window->contentItem(), "addTzFixedButton");
        QVERIFY(addTzFixedBtn && addTzFixedBtn->isVisible());
        clickItem(window, addTzFixedBtn);
        auto *addTzInput = findItem(window->contentItem(), "addTzZoneInput");
        QVERIFY(addTzInput);
        QTRY_VERIFY(addTzInput->isVisible());

        bridge.dispatch({{"type", "set_add_field"}, {"field", "name"}, {"value", "Travel Med"}});
        bridge.dispatch({{"type", "set_add_schedule_field"}, {"field", "times"}, {"value", "9:00 AM"}});
        bridge.dispatch({{"type", "set_add_timezone_policy"}, {"mode", "fixed_zone"}, {"zone_id", "Europe/London"}});
        auto *saveAddBtn = findItem(window->contentItem(), "saveAddButton");
        QVERIFY(saveAddBtn);
        QTRY_VERIFY(saveAddBtn->isVisible());
        clickItem(window, saveAddBtn);
        QTRY_COMPARE(bridge.screen(), QString("today"));

        // Verify fixed timezone chip on RemindersView and edit back to local clock.
        bridge.switchScreen("reminders");
        QTRY_VERIFY(!findAllVisibleItems(window->contentItem(), "reminderTimezoneChip").isEmpty());
        const auto remTzChips = findAllVisibleItems(window->contentItem(), "reminderTimezoneChip");
        QCOMPARE(remTzChips[0]->property("text").toString(), QString("Fixed TZ: Europe/London"));

        QString travelId;
        for (const QVariant &item : bridge.state().value("reminders").toMap().value("items").toList()) {
            const QVariantMap m = item.toMap();
            if (m.value("name").toString() == "Travel Med")
                travelId = m.value("id").toString();
        }
        QVERIFY(!travelId.isEmpty());
        bridge.dispatch({{"type", "toggle_edit_reminder"}, {"reminder_id", travelId}});
        auto *editTzLocalBtn = findItem(window->contentItem(), "editTzLocalButton");
        QVERIFY(editTzLocalBtn);
        QTRY_VERIFY(editTzLocalBtn->isVisible());
        clickItem(window, editTzLocalBtn);
        auto *saveEditBtn = findItem(window->contentItem(), "saveEditReminderButton");
        QVERIFY(saveEditBtn);
        QTRY_VERIFY(saveEditBtn->isVisible());
        clickItem(window, saveEditBtn);
        QTRY_VERIFY(findAllVisibleItems(window->contentItem(), "reminderTimezoneChip").isEmpty());

        // 2b. SpacingRulesDialog: open, create a rule, toggle active, delete, close.
        auto *spacingBtn = findItem(window->contentItem(), "spacingRulesButton");
        QVERIFY(spacingBtn && spacingBtn->isVisible());
        clickItem(window, spacingBtn);
        auto *spacingDialog = window->findChild<QObject *>("spacingRulesDialog");
        QVERIFY(spacingDialog);
        QTRY_VERIFY(spacingDialog->property("opened").toBool());
        auto *spacingRoot = spacingDialog->property("contentItem").value<QQuickItem *>();
        QVERIFY(spacingRoot);

        const QVariantList srCandidates =
            bridge.state().value("spacing_rules").toMap().value("candidate_reminders").toList();
        QVERIFY(srCandidates.size() >= 2);
        const QString remAId = srCandidates[0].toMap().value("id").toString();
        const QString remBId = srCandidates[1].toMap().value("id").toString();

        bridge.dispatch({
            {"type", "set_spacing_rule_draft"},
            {"reminder_a_id", remAId},
            {"reminder_b_id", remBId},
            {"min_gap_minutes", "240"},
            {"label", "4 hours apart"},
        });
        auto *saveRuleBtn = findItem(spacingRoot, "saveSpacingRuleButton");
        QVERIFY(saveRuleBtn);
        QTRY_VERIFY(saveRuleBtn->isEnabled());
        clickItem(window, saveRuleBtn);
        QTRY_COMPARE(bridge.state().value("spacing_rules").toMap().value("items").toList().size(), 1);

        const QString ruleId =
            bridge.state().value("spacing_rules").toMap().value("items").toList()[0].toMap().value("id").toString();
        bridge.dispatch({{"type", "toggle_spacing_rule_active"}, {"rule_id", ruleId}});
        QTRY_COMPARE(bridge.state().value("spacing_rules").toMap().value("active_count").toInt(), 0);
        bridge.dispatch({{"type", "delete_spacing_rule"}, {"rule_id", ruleId}});
        QTRY_COMPARE(bridge.state().value("spacing_rules").toMap().value("items").toList().size(), 0);

        auto *closeSpacingBtn = findItem(spacingRoot, "closeSpacingRulesDialogButton");
        QVERIFY(closeSpacingBtn);
        clickItem(window, closeSpacingBtn);
        QTRY_VERIFY(!spacingDialog->property("visible").toBool());

        // 2c. PlansDialog + separated Plan Proposals in ProposalsView.
        auto *plansBtn = findItem(window->contentItem(), "plansButton");
        QVERIFY(plansBtn && plansBtn->isVisible());
        clickItem(window, plansBtn);
        auto *plansDialog = window->findChild<QObject *>("plansDialog");
        QVERIFY(plansDialog);
        QTRY_VERIFY(plansDialog->property("opened").toBool());
        auto *plansRoot = plansDialog->property("contentItem").value<QQuickItem *>();
        QVERIFY(plansRoot);

        bridge.dispatch({{"type", "set_plan_draft_field"}, {"field", "name"}, {"value", "Procedure prep"}});
        bridge.dispatch({{"type", "set_plan_draft_field"}, {"field", "anchor_date"}, {"value", "2026-11-25"}});
        bridge.dispatch({{"type", "set_plan_draft_field"}, {"field", "anchor_time"}, {"value", "09:00"}});
        bridge.dispatch({{"type", "set_plan_step_field"}, {"index", 0}, {"field", "reminder_id"}, {"value", travelId}});
        bridge.dispatch({{"type", "set_plan_step_field"}, {"index", 0}, {"field", "offset_days"}, {"value", "-1"}});
        bridge.dispatch({{"type", "set_plan_step_field"}, {"index", 0}, {"field", "time"}, {"value", "18:30"}});
        auto *savePlanBtn = findItem(plansRoot, "savePlanButton");
        QVERIFY(savePlanBtn);
        clickItem(window, savePlanBtn);

        QTRY_COMPARE(bridge.state().value("plans").toMap().value("plans_count").toInt(), 1);
        QTRY_COMPARE(bridge.state().value("plans").toMap().value("pending_proposals_count").toInt(), 1);

        const QString planId =
            bridge.state().value("plans").toMap().value("items").toList()[0].toMap().value("id").toString();
        bridge.dispatch({
            {"type", "shift_plan_anchor"},
            {"plan_id", planId},
            {"anchor_date", "2026-11-27"},
            {"anchor_time", "10:00"},
        });
        QTRY_COMPARE(bridge.state().value("plans").toMap().value("pending_proposals_count").toInt(), 1);

        auto *closePlansBtn = findItem(plansRoot, "closePlansDialogButton");
        QVERIFY(closePlansBtn);
        clickItem(window, closePlansBtn);
        QTRY_VERIFY(!plansDialog->property("visible").toBool());

        // Approve the anchored plan proposal from ProposalsView (strictly separate from External Notices).
        bridge.switchScreen("proposals");
        auto *planPropsSection = findItem(window->contentItem(), "planProposalsSection");
        QVERIFY(planPropsSection && planPropsSection->isVisible());
        auto *approveStepBtn = findItem(window->contentItem(), "proposalsApproveStep_" + planId + "_step-1");
        QVERIFY(approveStepBtn);
        QTRY_VERIFY(approveStepBtn->isVisible());
        clickItem(window, approveStepBtn);
        QTRY_COMPARE(bridge.state().value("plans").toMap().value("pending_proposals_count").toInt(), 0);

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }

    void templatesAndAppointmentsWorkflowWithoutWarnings() {
        QTemporaryDir dir;
        Theme theme(dir.path());
        Bridge bridge;
        QVERIFY(bridge.loadScene("reminders"));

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
        window->resize(920, 960);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        window->requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(window));

        // 1. Save a medication reminder as a template directly from RemindersView.
        auto *saveTplBtn = findItem(window->contentItem(), "saveAsTemplateButton_r1");
        QVERIFY(saveTplBtn);
        QTRY_VERIFY(saveTplBtn->isVisible());
        clickItem(window, saveTplBtn);
        QTRY_COMPARE(bridge.state().value("templates").toMap().value("count").toInt(), 1);
        const QString savedTplId = bridge.state()
                                       .value("templates")
                                       .toMap()
                                       .value("items")
                                       .toList()[0]
                                       .toMap()
                                       .value("id")
                                       .toString();
        QVERIFY(!savedTplId.isEmpty());

        // 2. Switch to AddView -> From template card is visible; applying pre-fills form fields.
        bridge.switchScreen("add");
        auto *fromTemplateCard = findItem(window->contentItem(), "fromTemplateCard");
        QVERIFY(fromTemplateCard);
        QTRY_VERIFY(fromTemplateCard->isVisible());

        auto *applyTplBtn = findItem(window->contentItem(), "applyTemplateButton_" + savedTplId);
        QVERIFY(applyTplBtn);
        clickItem(window, applyTplBtn);
        auto *addNameInput = findItem(window->contentItem(), "addNameInput");
        auto *addDosageInput = findItem(window->contentItem(), "addDosageInput");
        QVERIFY(addNameInput && addDosageInput);
        QTRY_COMPARE(addNameInput->property("text").toString(), QString("Lisinopril"));
        QTRY_COMPARE(addDosageInput->property("text").toString(), QString("10 mg"));

        // 3. Delete the unused template inline from AddView -> From template card hides.
        auto *deleteTplBtn = findItem(window->contentItem(), "deleteTemplateButton_" + savedTplId);
        QVERIFY(deleteTplBtn);
        clickItem(window, deleteTplBtn);
        QTRY_COMPARE(bridge.state().value("templates").toMap().value("count").toInt(), 0);
        QTRY_VERIFY(!fromTemplateCard->isVisible());

        // 4. Quick Appointment preset in AddView creates a Task tagged "appointment" (ADR 0001).
        auto *apptPresetBtn = findItem(window->contentItem(), "appointmentPresetButton");
        QVERIFY(apptPresetBtn && apptPresetBtn->isVisible());
        clickItem(window, apptPresetBtn);
        QTRY_COMPARE(bridge.state().value("add").toMap().value("kind").toString(), QString("task"));
        QTRY_COMPARE(bridge.state().value("add").toMap().value("is_appointment").toBool(), true);
        auto *addTagsInput = findItem(window->contentItem(), "addTagsInput");
        QVERIFY(addTagsInput);
        QTRY_COMPARE(addTagsInput->property("text").toString(), QString("appointment"));

        bridge.dispatch({{"type", "set_add_field"}, {"field", "name"}, {"value", "Cardiology checkup"}});
        bridge.dispatch({{"type", "set_add_field"}, {"field", "instructions"}, {"value", "Bring medication list"}});
        bridge.dispatch({{"type", "save_add_as_template"}});
        QTRY_COMPARE(bridge.state().value("templates").toMap().value("count").toInt(), 1);
        QTRY_VERIFY(fromTemplateCard->isVisible());

        auto *saveAddBtn = findItem(window->contentItem(), "saveAddButton");
        QVERIFY(saveAddBtn);
        QTRY_VERIFY(saveAddBtn->isVisible());
        QCOMPARE(saveAddBtn->property("text").toString(), QString("Save appointment"));
        clickItem(window, saveAddBtn);
        QTRY_COMPARE(bridge.screen(), QString("today"));

        // 5. RemindersView -> Tasks -> Appointments filter shows highlighted row with Appointment badge.
        bridge.switchScreen("reminders");
        auto *remTasksTab = findItem(window->contentItem(), "remindersTabTasks");
        QVERIFY(remTasksTab);
        clickItem(window, remTasksTab);
        auto *apptFilterBtn = findItem(window->contentItem(), "remindersFilter_appointments");
        QVERIFY(apptFilterBtn);
        QTRY_VERIFY(apptFilterBtn->isVisible());
        clickItem(window, apptFilterBtn);

        QTRY_COMPARE(bridge.state().value("reminders").toMap().value("filter").toString(),
                     QString("appointments"));
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "reminderCard").size(), 1);
        QTRY_COMPARE(findAllVisibleItems(window->contentItem(), "appointmentBadge").size(), 1);
        const QVariantList apptItems = bridge.state().value("reminders").toMap().value("items").toList();
        QCOMPARE(apptItems.size(), 1);
        QCOMPARE(apptItems[0].toMap().value("name").toString(), QString("Cardiology checkup"));
        QCOMPARE(apptItems[0].toMap().value("kind").toString(), QString("task"));
        QCOMPARE(apptItems[0].toMap().value("is_appointment").toBool(), true);

        QVERIFY2(warnings.isEmpty(), qPrintable(warnings.join('\n')));
    }
};

QTEST_MAIN(TaskRxUiTests)
#include "ui_tests.moc"
