#pragma once

#include <QObject>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVariantMap>
#include <atomic>

struct TaskRxApp;

// Qt bridge wrapping taskrx_desktop_ffi. Marshals background notify callbacks
// onto the GUI thread and exposes the current snapshot and dispatch API to QML.
class Bridge : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap state READ state NOTIFY snapshotChanged)
    Q_PROPERTY(QString phase READ phase NOTIFY snapshotChanged)
    Q_PROPERTY(QString screen READ screen NOTIFY snapshotChanged)
    Q_PROPERTY(bool connected READ connected NOTIFY snapshotChanged)
    Q_PROPERTY(int pendingCount READ pendingCount NOTIFY snapshotChanged)
    Q_PROPERTY(bool hasData READ hasData NOTIFY snapshotChanged)
    Q_PROPERTY(bool alreadyRunning READ alreadyRunning NOTIFY snapshotChanged)
    Q_PROPERTY(QStringList scenes READ scenes CONSTANT)

public:
    explicit Bridge(QObject *parent = nullptr);
    ~Bridge() override;

    QVariantMap state() const { return m_state; }
    QString phase() const { return m_state.value(QStringLiteral("phase")).toString(); }
    QString screen() const { return m_state.value(QStringLiteral("screen")).toString(); }
    bool connected() const { return m_state.value(QStringLiteral("connected")).toBool(); }
    int pendingCount() const { return m_state.value(QStringLiteral("pending_count")).toInt(); }
    bool hasData() const { return m_state.value(QStringLiteral("has_data")).toBool(); }
    bool alreadyRunning() const { return m_state.value(QStringLiteral("already_running")).toBool(); }
    QStringList scenes() const;

    Q_INVOKABLE void startLive();
    Q_INVOKABLE bool loadScene(const QString &sceneName);
    Q_INVOKABLE void tick();
    Q_INVOKABLE void dispatch(const QVariantMap &action);
    Q_INVOKABLE void switchScreen(const QString &screenName);
    Q_INVOKABLE void signIn();
    Q_INVOKABLE void cancelSignIn();
    Q_INVOKABLE void signOut();
    Q_INVOKABLE void dismissToast();
    Q_INVOKABLE void copyToClipboard(const QString &text);

    QByteArray rawSnapshotJson() const { return m_lastJson; }

signals:
    void snapshotChanged();

private:
    static void onNotify(void *userData);
    void pullSnapshot();
    void startTickTimer();

    TaskRxApp *m_app = nullptr;
    QVariantMap m_state;
    QByteArray m_lastJson;
    QTimer m_tickTimer;
    std::atomic<bool> m_notifyQueued{false};
    std::atomic<bool> m_destroyed{false};
};
