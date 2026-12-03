#include "bridge.h"

#include <QClipboard>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonValue>
#include <QMetaObject>
#include <QVariantList>
#include <cmath>

#include "taskrx_desktop_ffi.h"

namespace {

// Preserves exact 53-bit integer timestamps from QML JS Numbers so serde_json's
// Rust i64 fields never receive `.0` floats or scientific notation.
QJsonValue toJsonValue(const QVariant &v) {
    if (!v.isValid() || v.isNull())
        return QJsonValue::Null;

    switch (v.typeId()) {
    case QMetaType::Bool:
        return QJsonValue(v.toBool());
    case QMetaType::Int:
    case QMetaType::UInt:
    case QMetaType::LongLong:
        return QJsonValue(v.toLongLong());
    case QMetaType::ULongLong:
        return QJsonValue(static_cast<qint64>(v.toULongLong()));
    case QMetaType::Double: {
        const double d = v.toDouble();
        if (std::isfinite(d) && std::trunc(d) == d
            && d >= -9007199254740991.0 && d <= 9007199254740991.0) {
            return QJsonValue(static_cast<qint64>(d));
        }
        return QJsonValue(d);
    }
    case QMetaType::QString:
        return QJsonValue(v.toString());
    case QMetaType::QVariantMap: {
        QJsonObject obj;
        const QVariantMap map = v.toMap();
        for (auto it = map.cbegin(); it != map.cend(); ++it)
            obj.insert(it.key(), toJsonValue(it.value()));
        return obj;
    }
    case QMetaType::QVariantList:
    case QMetaType::QStringList: {
        QJsonArray arr;
        const QVariantList list = v.toList();
        for (const QVariant &item : list)
            arr.append(toJsonValue(item));
        return arr;
    }
    default:
        return QJsonValue::fromVariant(v);
    }
}

} // namespace

Bridge::Bridge(QObject *parent) : QObject(parent), m_app(taskrx_app_new()) {
    if (m_app) {
        taskrx_app_set_notify(m_app, &Bridge::onNotify, this);
        pullSnapshot();
    }
    m_tickTimer.setInterval(1000);
    connect(&m_tickTimer, &QTimer::timeout, this, &Bridge::tick);
}

Bridge::~Bridge() {
    m_destroyed.store(true, std::memory_order_release);
    m_tickTimer.stop();
    if (m_app) {
        taskrx_app_set_notify(m_app, nullptr, nullptr);
        taskrx_app_free(m_app);
        m_app = nullptr;
    }
}

QStringList Bridge::scenes() const {
    QStringList out;
    char *raw = taskrx_app_list_scenes_json();
    if (!raw)
        return out;
    const QJsonDocument doc = QJsonDocument::fromJson(QByteArray(raw));
    taskrx_string_free(raw);
    for (const QJsonValue &val : doc.array())
        out.append(val.toString());
    return out;
}

void Bridge::startLive() {
    if (!m_app)
        return;
    taskrx_app_start_live(m_app);
    startTickTimer();
    pullSnapshot();
}

bool Bridge::loadScene(const QString &sceneName) {
    if (!m_app)
        return false;
    const QByteArray utf8 = sceneName.toUtf8();
    const bool ok = taskrx_app_load_scene(m_app, utf8.constData());
    pullSnapshot();
    return ok;
}

void Bridge::tick() {
    if (!m_app)
        return;
    taskrx_app_tick(m_app);
    pullSnapshot();
}

void Bridge::dispatch(const QVariantMap &action) {
    if (!m_app)
        return;
    const QJsonValue val = toJsonValue(action);
    const QByteArray payload = QJsonDocument(val.toObject()).toJson(QJsonDocument::Compact);
    taskrx_app_dispatch_json(m_app, payload.constData());
    pullSnapshot();
}

void Bridge::switchScreen(const QString &screenName) {
    dispatch({{QStringLiteral("type"), QStringLiteral("switch_screen")},
              {QStringLiteral("screen"), screenName}});
}

void Bridge::signIn() {
    dispatch({{QStringLiteral("type"), QStringLiteral("send_code")}});
}

void Bridge::cancelSignIn() {
    dispatch({{QStringLiteral("type"), QStringLiteral("change_email")}});
}

void Bridge::signOut() {
    dispatch({{QStringLiteral("type"), QStringLiteral("sign_out")}});
}

void Bridge::dismissToast() {
    dispatch({{QStringLiteral("type"), QStringLiteral("dismiss_toast")}});
}

void Bridge::copyToClipboard(const QString &text) {
    if (auto *clipboard = QGuiApplication::clipboard())
        clipboard->setText(text);
}

void Bridge::onNotify(void *userData) {
    auto *self = static_cast<Bridge *>(userData);
    if (!self || self->m_destroyed.load(std::memory_order_acquire))
        return;
    if (!self->m_notifyQueued.exchange(true, std::memory_order_acq_rel)) {
        QMetaObject::invokeMethod(
            self,
            [self]() {
                self->m_notifyQueued.store(false, std::memory_order_release);
                if (!self->m_destroyed.load(std::memory_order_acquire))
                    self->pullSnapshot();
            },
            Qt::QueuedConnection);
    }
}

void Bridge::pullSnapshot() {
    if (!m_app)
        return;
    char *raw = taskrx_app_snapshot_json(m_app);
    if (!raw)
        return;
    const QByteArray bytes(raw);
    taskrx_string_free(raw);
    if (bytes == m_lastJson)
        return;
    const QJsonDocument doc = QJsonDocument::fromJson(bytes);
    if (!doc.isObject())
        return;
    m_lastJson = bytes;
    m_state = doc.object().toVariantMap();
    emit snapshotChanged();
}

void Bridge::startTickTimer() {
    if (!m_tickTimer.isActive())
        m_tickTimer.start();
}
