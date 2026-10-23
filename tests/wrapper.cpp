#include "FeedHost.h"
#include "FiatPlugin.h"
#include "TransportOverride.h"

#include <QCoreApplication>
#include <QDateTime>
#include <QElapsedTimer>
#include <QFile>
#include <QHash>
#include <QHostAddress>
#include <QPointer>
#include <QSignalSpy>
#include <QTcpServer>
#include <QTcpSocket>
#include <QThread>
#include <common.h>
#include <host/PluginLibrary.h>

auto Host::get() -> Host * {
    return FeedHost::current();
}

auto fiatTestEndpoint() -> QString {
    return FeedHost::current()->endpoint();
}

class HttpFixture final : public QObject {
    Q_OBJECT
public:
    HttpFixture() {
        connect(&m_server, &QTcpServer::newConnection, this, &HttpFixture::onConnection,
                qontrol::UNIQUE);
    }

    auto listen() -> bool {
        return m_server.listen(QHostAddress::LocalHost, 0);
    }

    [[nodiscard]] auto endpoint() const -> QString {
        return QStringLiteral("http://127.0.0.1:%1").arg(m_server.serverPort());
    }

    [[nodiscard]] auto requests() const -> int {
        return m_requests;
    }

    [[nodiscard]] auto active() const -> bool {
        return !m_requests_by_socket.empty();
    }

    void hold(bool value) {
        m_hold = value;
    }

    void setTimeOffset(qint64 offset) {
        m_offset = offset;
    }

    void setPrice(int price) {
        m_price = price;
    }

    void failEur(bool fail) {
        m_fail_eur = fail;
    }

public slots:

    void onConnection() {
        while (m_server.hasPendingConnections()) {
            auto *socket = m_server.nextPendingConnection();
            m_requests_by_socket.insert(socket, {});
            connect(socket, &QTcpSocket::readyRead, this, &HttpFixture::onRequest, qontrol::UNIQUE);
            connect(socket, &QTcpSocket::disconnected, this, &HttpFixture::onDisconnected,
                    qontrol::UNIQUE);
        }
    }

    void onDisconnected() {
        auto *socket = qobject_cast<QTcpSocket *>(sender());
        m_requests_by_socket.remove(socket);
        socket->deleteLater();
    }

    void onRequest() {
        auto *socket = qobject_cast<QTcpSocket *>(sender());
        auto &request = m_requests_by_socket[socket];
        request += socket->readAll();
        if (!request.endsWith("\r\n\r\n")) {
            return;
        }
        ++m_requests;
        if (m_hold) {
            return;
        }
        auto path = QString::fromUtf8(request.split(' ').at(1)).split('/');
        auto source = path.at(1);
        auto currency = path.at(2);
        auto minute = (QDateTime::currentSecsSinceEpoch() + m_offset) / 60 * 60 - 60;
        QString body;
        if (source == QStringLiteral("Bitstamp")) {
            body = QStringLiteral(
                       R"({"data":{"pair":"BTC/%1","ohlc":[{"timestamp":"%2","close":"%3"}]}})")
                       .arg(currency)
                       .arg(minute)
                       .arg(m_price);
        } else if (source == QStringLiteral("Bitfinex")) {
            body = QStringLiteral("[[%1,1,%2,3,4,5]]").arg(minute * 1000).arg(m_price + 10);
        } else if (source == QStringLiteral("Coinbase")) {
            body = QStringLiteral("[[%1,1,2,3,%2,5]]").arg(minute).arg(m_price + 20);
        } else if (source == QStringLiteral("Kraken")) {
            body =
                QStringLiteral(
                    R"({"error":[],"result":{"XXBTZ%1":[[%2,"1","2","3","%3","4","5",1],[%4,"1","2","3","999","4","5",1]],"last":%2}})")
                    .arg(currency)
                    .arg(minute)
                    .arg(m_price + 30)
                    .arg(minute + 60);
        } else if (source == QStringLiteral("Ndax")) {
            body = QStringLiteral("[[%1,1,2,3,%2,5,6,7,1,%3]]")
                       .arg((minute + 60) * 1000)
                       .arg(m_price)
                       .arg(minute * 1000);
        }
        bool success = !body.isEmpty() && !(m_fail_eur && currency == QStringLiteral("EUR"));
        auto bytes = body.toUtf8();
        socket->write(QByteArray("HTTP/1.1 ") + (success ? "200 OK" : "403 Forbidden") +
                      "\r\nContent-Length: " + QByteArray::number(bytes.size()) +
                      "\r\nConnection: close\r\n\r\n" + bytes);
        socket->disconnectFromHost();
    }

private:
    QTcpServer m_server;
    QHash<QTcpSocket *, QByteArray> m_requests_by_socket;
    int m_requests = 0;
    int m_price = 100;
    qint64 m_offset = 0;
    bool m_hold = false;
    bool m_fail_eur = false;
};

namespace {
template <typename Predicate> auto waitFor(Predicate predicate) -> bool {
    QElapsedTimer elapsed;
    elapsed.start();
    while (!predicate() && elapsed.elapsed() < 5000) {
        QCoreApplication::processEvents();
        QThread::msleep(1);
    }
    return predicate();
}

auto check(bool condition, const char *message) -> bool {
    if (!condition) {
        qCritical() << message;
    }
    return condition;
}

auto exerciseFeed() -> bool {
    HttpFixture server;
    if (!check(server.listen(), "fixture listens")) {
        return false;
    }
    FiatInstance feed(fiat::test_backend(server.endpoint().toStdString()));
    PriceFeedCoordinator coordinator;
    QSignalSpy rates(&feed, &IFeed::conversionRate);
    coordinator.addSource(QStringLiteral("test"), QStringLiteral("prices"), &feed);
    // Fetch and push must happen even though no source is selected.
    if (!check(waitFor([&rates]() { return rates.count() >= 6; }),
               "unselected feed fetches immediately")) {
        return false;
    }
    coordinator.select(QStringLiteral("test"), QStringLiteral("USD"));
    if (!check(waitFor([&coordinator]() { return coordinator.selected().rate == 120; }),
               "four-source upper median reaches real host cache")) {
        return false;
    }
    if (!check(coordinator.sources().first().currencies.size() == 6 &&
                   coordinator.feeSources().empty(),
               "all fiat currencies advertised, no fee capability")) {
        return false;
    }
    coordinator.select(QStringLiteral("test"), QStringLiteral("CAD"));
    if (!check(!coordinator.selected().rate.has_value(),
               "two responding CAD sources never emit a price")) {
        return false;
    }
    auto reqId = feed.requestRates({QStringLiteral("USD"), QStringLiteral("CAD")});
    if (!check(reqId != 0 && rates.last().at(0).toULongLong() == reqId &&
                   rates.last().at(2).toDouble() == 0,
               "request IDs match and unavailable CAD explicitly withdraws")) {
        return false;
    }
    coordinator.select(QStringLiteral("test"), QStringLiteral("USD"));
    if (!check(feed.testAdvanceClock(300), "clock advances")) {
        return false;
    }
    feed.onPoll();
    if (!check(!coordinator.selected().rate.has_value(), "candle expiry withdraws cached quote")) {
        return false;
    }
    if (!check(waitFor([&server]() { return !server.active(); }), "prior requests finished")) {
        return false;
    }
    server.setTimeOffset(300);
    server.setPrice(200);
    server.failEur(true);
    feed.testRequestPoll();
    if (!check(waitFor([&coordinator]() { return coordinator.selected().rate == 220; }),
               "fresh quorum recovers same feed")) {
        return false;
    }
    coordinator.select(QStringLiteral("test"), QStringLiteral("EUR"));
    if (!check(!coordinator.selected().rate.has_value(),
               "EUR outage independent of recovered USD")) {
        return false;
    }
    if (!check(waitFor([&server]() { return !server.active(); }), "recovery responses finished")) {
        return false;
    }
    server.failEur(false);
    feed.testRequestPoll();
    if (!check(waitFor([&coordinator]() { return coordinator.selected().rate == 220; }),
               "EUR recovers independently")) {
        return false;
    }
    QSignalSpy stopped(&feed, &FiatInstance::stopped);
    feed.stop();
    if (!check(waitFor([&stopped]() { return stopped.count() == 1; }),
               "native worker shutdown completes")) {
        return false;
    }
    if (!check(!coordinator.selected().rate.has_value(), "stop withdraws cached rates")) {
        return false;
    }
    auto count = rates.count();
    feed.stop();
    feed.onPoll();
    return check(rates.count() == count, "no updates after stop");
}

auto exerciseLoader(const QString &path, bool active) -> bool {
    QFile file(path);
    if (!check(file.open(QIODevice::ReadOnly), "library is readable")) {
        return false;
    }
    auto bytes = file.readAll();
    HttpFixture server;
    if (!check(server.listen(), "loader fixture listens")) {
        return false;
    }
    FeedHost host(server.endpoint());
    for (bool stalled : {true, false}) {
        server.hold(stalled);
        auto requests = server.requests();
        PluginLibrary library;
        if (!check(library.load(bytes, file.fileName().section('/', -1)),
                   "real PluginLibrary loads plugin")) {
            qCritical() << library.errorString();
            return false;
        }
        auto *plugin = qobject_cast<IPlugin *>(library.instance());
        if (!check(plugin != nullptr &&
                       plugin->meta().value(QStringLiteral("id")) == QStringLiteral("fiat"),
                   "plugin ABI and metadata")) {
            return false;
        }
        auto *module = plugin->modules().first();
        {
            QSignalSpy autostart(module, QOverload<ReqId, QStringList>::of(&IModule::autoStart));
            module->autoStart();
            if (!check(autostart.count() == 1 && autostart.first().at(1).toStringList() ==
                                                     QStringList{QStringLiteral("fiat.prices")},
                       "single service autostart")) {
                return false;
            }
        }
        bool valid = true;
        if (active) {
            module->startInstance(QStringLiteral("fiat.prices"));
            QPointer<IFeed> feed = host.instance()->feed();
            valid = check(waitFor([&server, requests]() { return server.requests() > requests; }),
                          "loaded worker fetches fake API");
            if (!stalled) {
                valid = check(waitFor([&host]() { return host.selectedPrice().rate == 120; }),
                              "reloaded plugin publishes fresh quorum") &&
                        valid;
            }
            QElapsedTimer elapsed;
            elapsed.start();
            host.stop();
            valid = check(elapsed.elapsed() < 1000 && !feed.isNull(),
                          "registration removal does not claim native shutdown completion") &&
                    valid;
            QSignalSpy shutdown(module, &IModule::shutdownFinished);
            module->shutdown(1);
            valid =
                check(waitFor([&shutdown]() { return shutdown.count() == 1; }) &&
                          shutdown.first().at(0).toULongLong() == 1 &&
                          shutdown.first().at(1).toString().isEmpty() && feed.isNull() &&
                          elapsed.elapsed() < 1000,
                      "module completion proves already-closing worker teardown before unload") &&
                valid;
        } else {
            QSignalSpy shutdown(module, &IModule::shutdownFinished);
            module->shutdown(1);
            valid = check(shutdown.count() == 1 && shutdown.first().at(1).toString().isEmpty(),
                          "idle module confirms safe shutdown");
        }
        bool unloaded = check(library.unload(), "actual library unload");
        bool closed =
            check(waitFor([&server]() { return !server.active(); }), "no sockets survive unload");
        QCoreApplication::processEvents();
        if (!valid || !unloaded || !closed ||
            !check(host.priceSources().empty() && !host.selectedPrice().rate.has_value(),
                   "no late cached rate resurrection")) {
            return false;
        }
    }
    return true;
}
} // namespace

auto main(int argc, char **argv) -> int {
    QCoreApplication app(argc, argv);
    if (argc != 3 || !exerciseFeed() || !exerciseLoader(QString::fromLocal8Bit(argv[1]), false) ||
        !exerciseLoader(QString::fromLocal8Bit(argv[2]), true)) {
        return 1;
    }
    qInfo() << "fiat wrapper, quorum, expiry, recovery, cancellation and real loader checks passed";
    return 0;
}

#include "wrapper.moc"
