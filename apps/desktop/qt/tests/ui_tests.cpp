#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQmlApplicationEngine>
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

        // Signed-out Sign in button checks contrast-safe accentForeground
        auto *signInBtn = findItem(window->contentItem(), "signInButton");
        QVERIFY(signInBtn);
        QVERIFY(signInBtn->isVisible());
        QCOMPARE(signInBtn->property("contentItem").value<QQuickItem *>()->property("color").value<QColor>(),
                 theme.accentForeground());

        // Load day scene and check Medications + day pager + Show/Hide done
        QVERIFY(bridge.loadScene("day"));
        QTRY_COMPARE(bridge.phase(), QString("signed_in"));
        QTRY_COMPARE(bridge.screen(), QString("today"));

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

        // Clicking Take in headless mode emits a toast and can be dismissed
        QQuickItem *takeBtn = nullptr;
        QTRY_VERIFY((takeBtn = findButtonByText(window->contentItem(), "Take")) != nullptr);
        clickItem(window, takeBtn);
        auto *toastBar = findItem(window->contentItem(), "toastBar");
        QVERIFY(toastBar);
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

        QTest::keyClick(window, Qt::Key_6);
        QTRY_COMPARE(bridge.screen(), QString("add"));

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
        auto *addNameInput = findItem(window->contentItem(), "addNameInput");
        QVERIFY(addNameInput);
        QTRY_VERIFY(!addNameInput->property("text").toString().isEmpty());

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

        // Offline scene shows offline banner
        QVERIFY(bridge.loadScene("offline"));
        auto *offlineBanner = findItem(window->contentItem(), "offlineBanner");
        QVERIFY(offlineBanner);
        QTRY_VERIFY(offlineBanner->isVisible());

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
};

QTEST_MAIN(TaskRxUiTests)
#include "ui_tests.moc"
