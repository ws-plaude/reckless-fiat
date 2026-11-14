#pragma once

#include "silent-fiat/src/lib.rs.h"

#include <QObject>
#include <QTimer>
#include <interfaces/feed.h>
#include <interfaces/instance.h>
#include <interfaces/module.h>
#include <memory>
#include <optional>

class QThread;

class FiatInstance final : public IFeed, public IInstance {
    Q_OBJECT
    Q_INTERFACES(IInstance IFeed)

public:
    explicit FiatInstance(const QString &proxy = {}, const QString &username = {},
                          const QString &password = {});
    ~FiatInstance() override;
    [[nodiscard]] auto id() const -> QString override;
    void stop() override;
    auto account() -> IAccount * override;
    auto feed() -> IFeed * override;
    auto signer() -> ISigner * override;
    auto theme() -> IThemeProvider * override;
    [[nodiscard]] auto implemented() const -> bool override;
    auto raw(const QByteArray &request) -> ReqId override;
    auto currencies() -> ReqId override;
    auto requestRates(const QStringList &currencies) -> ReqId override;

signals:
    void stopped();

public:
#ifdef FIAT_TEST_TRANSPORT
    explicit FiatInstance(rust::Box<fiat::Backend> backend);
#endif
#ifdef FIAT_TEST_CLOCK
    auto testAdvanceClock(quint64 seconds) -> bool;
    void testRequestPoll();
#endif

public slots:
    void onPoll();
    void onWorkerFinished();

protected:
    void start();
    auto nextRequest() -> ReqId;
    auto snapshot() -> fiat::Snapshot;

private:
    std::optional<rust::Box<fiat::Backend>> m_backend;
    QThread *m_worker = nullptr;
    QTimer m_poll_timer;
    ReqId m_next_request = 0;
    quint64 m_revision = 0;
    bool m_stopping = false;
};

class FiatModule final : public IModule {
    Q_OBJECT
public:
    explicit FiatModule(QObject *parent = nullptr);
    ~FiatModule() override = default;
    [[nodiscard]] auto meta() const -> QMap<QString, QString> override;
    auto list() -> ReqId override;
    auto autoStart() -> ReqId override;
    void startInstance(const QString &id) override;
    void shutdown(ReqId req_id) override;

public slots:
    void onInstanceRemoved(const QString &id);
    void onInstanceStopped();

private:
    std::unique_ptr<FiatInstance> m_instance;
    ReqId m_next_request = 0;
    ReqId m_shutdown_request = 0;
    bool m_stopping = false;
};

class FiatPlugin final : public QObject, public IPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID RECKLESS_IPlugin_IID FILE "fiat.json")
    Q_INTERFACES(IPlugin)
public:
    FiatPlugin();
    [[nodiscard]] auto meta() const -> QMap<QString, QString> override;
    [[nodiscard]] auto modules() const -> QList<IModule *> override;

private:
    FiatModule *m_module = nullptr;
};
