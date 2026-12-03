// TaskRx on the desktop: see your day and answer it; the phone does the reminding.

#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QIcon>
#include <QJsonArray>
#include <QJsonDocument>
#include <QKeySequence>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QStringList>
#include <QTextStream>
#include <QTimer>
#include <QUrl>

#include "bridge.h"
#include "taskrx_desktop_ffi.h"
#include "theme.h"

namespace {

struct CliOptions {
    bool listScenes = false;
    bool showHelp = false;
    bool showVersion = false;
    QString snapPath;
    QString sceneName;
    bool hasSnap = false;
    bool hasScene = false;
    QString error;
};

CliOptions parseArgs(int argc, char *argv[]) {
    CliOptions opts;
    for (int i = 1; i < argc; ++i) {
        const QString arg = QString::fromLocal8Bit(argv[i]);
        if (arg == QStringLiteral("--list-scenes")) {
            opts.listScenes = true;
        } else if (arg == QStringLiteral("--help") || arg == QStringLiteral("-h")) {
            opts.showHelp = true;
        } else if (arg == QStringLiteral("--version") || arg == QStringLiteral("-v")) {
            opts.showVersion = true;
        } else if (arg == QStringLiteral("--snap")) {
            if (i + 1 >= argc) {
                opts.error = QStringLiteral("--snap requires an output path");
                return opts;
            }
            opts.snapPath = QString::fromLocal8Bit(argv[++i]);
            opts.hasSnap = true;
        } else if (arg.startsWith(QStringLiteral("--snap="))) {
            opts.snapPath = arg.mid(7);
            opts.hasSnap = true;
        } else if (arg == QStringLiteral("--scene")) {
            if (i + 1 >= argc) {
                opts.error = QStringLiteral("--scene requires a scene name");
                return opts;
            }
            opts.sceneName = QString::fromLocal8Bit(argv[++i]);
            opts.hasScene = true;
        } else if (arg.startsWith(QStringLiteral("--scene="))) {
            opts.sceneName = arg.mid(8);
            opts.hasScene = true;
        } else {
            opts.error = QStringLiteral("Unknown option: ") + arg;
            return opts;
        }
    }
    return opts;
}

void printHelp() {
    QTextStream out(stdout);
    out << "Usage: taskrx-desktop [OPTIONS]\n\n"
        << "Options:\n"
        << "  --snap <path>      Render a scene offscreen to a PNG and exit\n"
        << "  --scene <name>     Scene to load with --snap or OMARCHY_LOOK_SCREENSHOT (default: day)\n"
        << "  --list-scenes      Print available headless scene names and exit\n"
        << "  -h, --help         Show this help message and exit\n"
        << "  -v, --version      Show version information and exit\n";
}

int printScenes() {
    QTextStream out(stdout);
    char *raw = taskrx_app_list_scenes_json();
    if (!raw)
        return 1;
    const QJsonDocument doc = QJsonDocument::fromJson(QByteArray(raw));
    taskrx_string_free(raw);
    for (const QJsonValue &val : doc.array())
        out << val.toString() << '\n';
    return 0;
}

bool saveScreenshot(QQmlApplicationEngine &engine, const QString &path) {
    if (engine.rootObjects().isEmpty())
        return false;
    auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
    if (!window)
        return false;
    const QFileInfo info(path);
    if (!info.dir().exists())
        info.dir().mkpath(QStringLiteral("."));
    return window->grabWindow().save(path);
}

} // namespace

int main(int argc, char *argv[]) {
    const CliOptions cli = parseArgs(argc, argv);
    if (!cli.error.isEmpty()) {
        QTextStream(stderr) << cli.error << '\n';
        return 1;
    }
    if (cli.showHelp) {
        printHelp();
        return 0;
    }
    if (cli.showVersion) {
        QTextStream(stdout) << "taskrx-desktop 0.1.0\n";
        return 0;
    }
    if (cli.listScenes)
        return printScenes();

    const QString lookShot = qEnvironmentVariable("OMARCHY_LOOK_SCREENSHOT");
    const bool headlessShot = cli.hasSnap || !lookShot.isEmpty();
    if (headlessShot && qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM"))
        qputenv("QT_QPA_PLATFORM", "offscreen");

    QGuiApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("taskrx-desktop"));
    app.setApplicationDisplayName(QStringLiteral("TaskRx"));
    app.setApplicationVersion(QStringLiteral("0.1.0"));
    app.setDesktopFileName(QStringLiteral("taskrx-desktop"));
    app.setWindowIcon(QIcon::fromTheme(QStringLiteral("taskrx-desktop"),
                                       QIcon(QStringLiteral(":/taskrx-desktop.svg"))));

    QQuickStyle::setStyle(QStringLiteral("Material"));

    Theme theme;
    Bridge bridge;

    if (headlessShot) {
        QString scene = cli.hasScene ? cli.sceneName : qEnvironmentVariable("OMARCHY_LOOK_SCENE");
        if (scene.isEmpty())
            scene = QStringLiteral("day");
        if (!bridge.loadScene(scene)) {
            QTextStream(stderr) << "Unknown scene: " << scene << '\n';
            return 1;
        }
    } else {
        QObject::connect(&bridge, &Bridge::snapshotChanged, &app, [&bridge]() {
            if (bridge.alreadyRunning()) {
                QTextStream(stderr) << "TaskRx is already running.\n";
                QCoreApplication::exit(0);
            }
        });
        bridge.startLive();
        if (bridge.alreadyRunning()) {
            QTextStream(stderr) << "TaskRx is already running.\n";
            return 0;
        }
    }

    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("theme"), &theme);
    engine.rootContext()->setContextProperty(QStringLiteral("bridge"), &bridge);
    engine.load(QUrl(QStringLiteral("qrc:/Main.qml")));
    if (engine.rootObjects().isEmpty())
        return 1;

    if (cli.hasSnap) {
        const QString snapPath = cli.snapPath;
        QTimer::singleShot(250, &app, [&engine, snapPath]() {
            const bool ok = saveScreenshot(engine, snapPath);
            if (!ok) {
                QTextStream(stderr) << "Failed to save screenshot to " << snapPath << '\n';
                QCoreApplication::exit(1);
                return;
            }
            QCoreApplication::quit();
        });
    } else if (!lookShot.isEmpty()) {
        const QStringList size = qEnvironmentVariable("OMARCHY_LOOK_SIZE").split(QLatin1Char('x'));
        if (auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
            window && size.size() == 2) {
            window->resize(size[0].toInt(), size[1].toInt());
        }
        const QStringList keys =
            qEnvironmentVariable("OMARCHY_LOOK_KEYS").split(QLatin1Char(' '), Qt::SkipEmptyParts);
        for (int i = 0; i < keys.size(); ++i) {
            QTimer::singleShot(400 + i * 250, &app, [&engine, key = QKeySequence(keys[i])]() {
                if (engine.rootObjects().isEmpty())
                    return;
                for (QObject *shortcut :
                     engine.rootObjects().constFirst()->findChildren<QObject *>()) {
                    if (qstrcmp(shortcut->metaObject()->className(), "QQuickShortcut") == 0
                        && shortcut->property("enabled").toBool()
                        && QKeySequence(shortcut->property("sequence").toString()) == key) {
                        QMetaObject::invokeMethod(shortcut, "activated");
                        break;
                    }
                }
            });
        }
        const int delay = qEnvironmentVariableIsSet("OMARCHY_LOOK_DELAY_MS")
                              ? qEnvironmentVariableIntValue("OMARCHY_LOOK_DELAY_MS")
                              : 500;
        QTimer::singleShot(400 + keys.size() * 250 + delay, &app, [&engine, lookShot]() {
            const bool ok = saveScreenshot(engine, lookShot);
            QCoreApplication::exit(ok ? 0 : 1);
        });
    }

    return app.exec();
}
