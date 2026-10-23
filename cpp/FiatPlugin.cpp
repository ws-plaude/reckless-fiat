#include "FiatPlugin.h"

#ifdef FIAT_LOADER_FIXTURE
#include "TransportOverride.h"
#endif

#include <QThread>
#include <common.h>
#include <interfaces/host.h>
#include <memory>
#include <optional>
#include <string>
#include <utility>

namespace {
constexpr int SNAPSHOT_INTERVAL_MS = 100;

auto instanceId() -> QString {
    return QStringLiteral("fiat.prices");
}

auto currencyList() -> QStringList {
    QStringList result;
    for (const auto &currency : fiat::currencies()) {
        result.append(QString::fromStdString(std::string(currency)));
    }
    return result;
}
} // namespace

FiatInstance::FiatInstance(const QString &proxy, const QString &username, const QString &password)
    : m_backend(
          fiat::backend(proxy.toStdString(), username.toStdString(), password.toStdString())) {
    start();
}

#ifdef FIAT_TEST_TRANSPORT
FiatInstance::FiatInstance(rust::Box<fiat::Backend> backend) : m_backend(std::move(backend)) {
    start();
}
#endif

FiatInstance::~FiatInstance() {
    stop();
    if (m_worker != nullptr) {
        m_worker->wait();
        delete m_worker;
    }
}

void FiatInstance::start() {
    if (!m_backend.value()->is_ok()) {
        return;
    }
    connect(&m_poll_timer, &QTimer::timeout, this, &FiatInstance::onPoll, qontrol::UNIQUE);
    m_worker = QThread::create([this]() { m_backend.value()->run(); });
    connect(m_worker, &QThread::finished, this, &FiatInstance::onWorkerFinished, qontrol::UNIQUE);
    m_worker->start();
    m_poll_timer.start(SNAPSHOT_INTERVAL_MS);
}

auto FiatInstance::id() const -> QString {
    return instanceId();
}

void FiatInstance::stop() {
    if (m_stopping) {
        return;
    }
    m_stopping = true;
    m_poll_timer.stop();
    if (m_backend.has_value()) {
        m_backend.value()->cancel();
    }
    for (const auto &currency : currencyList()) {
        emit conversionRate(0, currency, 0);
    }
    emit IFeed::currencies(0, {});
    if (m_worker == nullptr) {
        emit stopped();
    }
}

void FiatInstance::onWorkerFinished() {
    // finished has arrived; join also accounts for native thread-local destructors.
    m_worker->wait();
    delete m_worker;
    m_worker = nullptr;
    m_backend.reset();
    if (m_stopping) {
        emit stopped();
    }
}

auto FiatInstance::account() -> IAccount * {
    return nullptr;
}

auto FiatInstance::feed() -> IFeed * {
    return this;
}

auto FiatInstance::signer() -> ISigner * {
    return nullptr;
}

auto FiatInstance::theme() -> IThemeProvider * {
    return nullptr;
}

auto FiatInstance::implemented() const -> bool {
    return true;
}

auto FiatInstance::nextRequest() -> ReqId {
    if (++m_next_request == 0) {
        ++m_next_request;
    }
    return m_next_request;
}

auto FiatInstance::raw([[maybe_unused]] const QByteArray &request) -> ReqId {
    auto reqId = nextRequest();
    emit error(reqId, QStringLiteral("raw requests are not supported"));
    return reqId;
}

auto FiatInstance::currencies() -> ReqId {
    auto reqId = nextRequest();
    emit IFeed::currencies(reqId,
                           !m_stopping && m_worker != nullptr ? currencyList() : QStringList{});
    if (m_backend.has_value() && !m_backend.value()->is_ok()) {
        emit error(reqId, QString::fromStdString(std::string(m_backend.value()->get_error())));
    }
    return reqId;
}

auto FiatInstance::snapshot() -> fiat::Snapshot {
    if (m_stopping || !m_backend.has_value()) {
        return {};
    }
    return m_backend.value()->snapshot();
}

auto FiatInstance::requestRates(const QStringList &currencies) -> ReqId {
    auto reqId = nextRequest();
    auto value = snapshot();
    for (const auto &currency : currencies) {
        double rate = 0;
        for (const auto &quote : value.rates) {
            if (QString::fromStdString(std::string(quote.currency)) == currency) {
                rate = quote.value;
                break;
            }
        }
        emit conversionRate(reqId, currency, rate);
    }
    return reqId;
}

#ifdef FIAT_TEST_CLOCK
auto FiatInstance::testAdvanceClock(quint64 seconds) -> bool {
    return m_backend.has_value() && m_backend.value()->test_advance_clock(seconds);
}

void FiatInstance::testRequestPoll() {
    if (m_backend.has_value()) {
        m_backend.value()->test_request_poll();
    }
}
#endif

void FiatInstance::onPoll() {
    if (m_stopping || !m_backend.has_value()) {
        return;
    }
    auto value = snapshot();
    if (value.revision == m_revision) {
        return;
    }
    m_revision = value.revision;
    for (const auto &quote : value.rates) {
        emit conversionRate(0, QString::fromStdString(std::string(quote.currency)), quote.value);
    }
    if (!value.error.empty()) {
        emit error(std::nullopt, QString::fromStdString(std::string(value.error)));
    }
}

FiatModule::FiatModule(QObject *parent) : IModule(parent) {
    auto *host = Host::get();
    if (host != nullptr) {
        connect(host->events(), &HostEvents::instanceRemoved, this, &FiatModule::onInstanceRemoved,
                qontrol::UNIQUE);
    }
}

auto FiatModule::meta() const -> QMap<QString, QString> {
    return {{QStringLiteral("id"), QStringLiteral("fiat.module")},
            {QStringLiteral("name"), QStringLiteral("Fiat prices")},
            {QStringLiteral("version"), QStringLiteral("0.1.0")}};
}

auto FiatModule::list() -> ReqId {
    auto reqId = ++m_next_request;
    emit instances(reqId, {});
    return reqId;
}

auto FiatModule::autoStart() -> ReqId {
    auto reqId = ++m_next_request;
    emit IModule::autoStart(reqId, {instanceId()});
    return reqId;
}

void FiatModule::startInstance(const QString &id) {
    if (m_stopping) {
        return;
    }
    if (id != instanceId()) {
        emit error(std::nullopt, QStringLiteral("unknown fiat instance"));
        return;
    }
    if (m_instance != nullptr) {
        return;
    }
    auto *host = Host::get();
    if (host == nullptr) {
        emit error(std::nullopt, QStringLiteral("fiat host is unavailable"));
        return;
    }
#ifdef FIAT_LOADER_FIXTURE
    m_instance =
        std::make_unique<FiatInstance>(fiat::test_backend(fiatTestEndpoint().toStdString()));
#else
    m_instance = std::make_unique<FiatInstance>();
#endif
    connect(m_instance.get(), &FiatInstance::stopped, this, &FiatModule::onInstanceStopped,
            static_cast<Qt::ConnectionType>(qontrol::UNIQUE | Qt::QueuedConnection));
    host->registerInstance(id, m_instance.get(), this);
}

void FiatModule::onInstanceRemoved(const QString &id) {
    if (id == instanceId()) {
        if (m_instance != nullptr) {
            m_instance->stop();
        }
    }
}

void FiatModule::shutdown(ReqId req_id) {
    m_stopping = true;
    m_shutdown_request = req_id;
    if (m_instance != nullptr) {
        m_instance->stop();
    } else {
        emit shutdownFinished(req_id, QString());
    }
}

void FiatModule::onInstanceStopped() {
    m_instance.reset();
    if (m_stopping) {
        emit shutdownFinished(m_shutdown_request, QString());
    }
}

FiatPlugin::FiatPlugin() : m_module(new FiatModule(this)) {
}

auto FiatPlugin::meta() const -> QMap<QString, QString> {
    return {{QStringLiteral("id"), QStringLiteral("fiat")},
            {QStringLiteral("name"), QStringLiteral("Fiat prices")},
            {QStringLiteral("version"), QStringLiteral("0.1.0")}};
}

auto FiatPlugin::modules() const -> QList<IModule *> {
    return {m_module};
}
