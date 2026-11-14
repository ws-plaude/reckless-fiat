#pragma once

#include <QDebug>
#include <host/PriceFeedCoordinator.h>
#include <interfaces/host.h>
#include <interfaces/instance.h>
#include <utility>

class FeedHost final : public Host {
public:
    explicit FeedHost(QString endpoint) : m_endpoint(std::move(endpoint)) {
        if (m_active != nullptr) {
            qFatal("one fixture host at a time");
        }
        m_active = this;
    }

    ~FeedHost() override {
        if (m_instance != nullptr) {
            qFatal("instance must stop before host destruction");
        }
        m_active = nullptr;
    }

    static auto current() -> FeedHost * {
        return m_active;
    }

    [[nodiscard]] auto endpoint() const -> QString {
        return m_endpoint;
    }

    [[nodiscard]] auto instance() const -> IInstance * {
        return m_instance;
    }

    void registerInstance(const QString &id, IInstance *instance, IModule *owner) override {
        if (m_instance != nullptr || instance == nullptr || owner == nullptr) {
            qFatal("invalid registration");
        }
        m_id = QString(id.constData(), id.size());
        m_instance = instance;
        m_owner = owner;
        m_prices.addSource(m_id, QStringLiteral("fixture"), instance->feed());
        m_prices.select(m_id, QStringLiteral("USD"));
        emit m_events.instanceRegistered(m_id);
    }

    void removeInstance(const QString &id, IModule *owner) override {
        if (id != m_id || owner != m_owner || m_instance == nullptr) {
            qFatal("invalid removal");
        }
        auto connection = m_prices.removeSource(m_id);
        m_instance->stop();
        connection.reset();
        m_instance = nullptr;
        m_owner = nullptr;
        emit m_events.instanceRemoved(m_id);
    }

    void stop() {
        if (m_instance != nullptr) {
            removeInstance(m_id, m_owner);
        }
    }

    auto events() -> HostEvents * override {
        return &m_events;
    }

    [[nodiscard]] auto instances(IModule *caller) -> QList<IInstance *> override {
        return caller == m_owner && m_instance != nullptr ? QList<IInstance *>{m_instance}
                                                          : QList<IInstance *>{};
    }

    [[nodiscard]] auto priceSources() const -> QList<PriceSource> override {
        return m_prices.sources();
    }

    [[nodiscard]] auto selectedPrice() const -> SelectedPrice override {
        return m_prices.selected();
    }

    void selectPrice(const QString &source, const QString &currency) override {
        m_prices.select(source, currency);
    }

    [[nodiscard]] auto feeSources() const -> QList<FeeSource> override {
        return m_prices.feeSources();
    }

    [[nodiscard]] auto selectedFees() const -> SelectedFees override {
        return m_prices.selectedFees();
    }

    void selectFees(const FeePreferences & /*preferences*/) override {
        unsupported();
    }

    auto createQrDisplay(QWidget * /*parent*/) -> IQrDisplayWidget * override {
        unsupported();
    }

    auto createScanProgress(QWidget * /*parent*/) -> IScanProgressWidget * override {
        unsupported();
    }

    auto createStepTrail(QWidget * /*parent*/) -> IStepTrailWidget * override {
        unsupported();
    }

    auto createConfirmModal(QWidget * /*over*/, const plugin::Confirmation & /*request*/)
        -> QDialog * override {
        unsupported();
    }

    void retireInstance(IInstance * /*self*/) override {
        unsupported();
    }

    [[nodiscard]] auto signers() const -> QList<plugin::SignerEntry> override {
        unsupported();
    }

    void setKeys(IKeys * /*keys*/, IModule * /*owner*/) override {
        unsupported();
    }

    [[nodiscard]] auto keys(IModule * /*caller*/) -> IKeys * override {
        unsupported();
    }

    [[nodiscard]] auto transactions(IModule * /*caller*/) -> ITransactions * override {
        unsupported();
    }

    auto requestAccess(IModule * /*caller*/, plugin::Access /*wanted*/) -> plugin::Access override {
        unsupported();
    }

    auto storage(IModule * /*caller*/) -> IStorage * override {
        unsupported();
    }

    void requestSignerPolling(IModule * /*requester*/, bool /*enabled*/) override {
        unsupported();
    }

    void refreshLauncher() override {
        unsupported();
    }

    auto openTab(QWidget * /*content*/, IInstance * /*owner*/, PagePlacement /*placement*/)
        -> TabId override {
        unsupported();
    }

    void showInstanceTab(const QString & /*instance_id*/) override {
        unsupported();
    }

    void setTabTitle(TabId /*tab*/, const QString & /*title*/) override {
        unsupported();
    }

    void closeTab(TabId /*tab*/, bool /*delete_content*/) override {
        unsupported();
    }

    auto addSettingSection(QWidget * /*content*/, IInstance * /*owner*/, const QString & /*title*/)
        -> SectionId override {
        unsupported();
    }

    void delSettingSection(SectionId /*section*/) override {
        unsupported();
    }

    [[nodiscard]] auto settingSections() const -> QList<SettingSectionView> override {
        unsupported();
    }

    auto openWizard(QWidget * /*content*/, IInstance * /*owner*/) -> WizardId override {
        unsupported();
    }

    void closeWizard(WizardId /*wizard*/) override {
        unsupported();
    }

    auto i18n() -> HostI18n * override {
        unsupported();
    }

protected:
    [[noreturn]] static void unsupported() {
        qFatal("unexpected non-price host call");
    }

private:
    inline static FeedHost *m_active = nullptr;
    QString m_endpoint;
    QString m_id;
    IInstance *m_instance = nullptr;
    IModule *m_owner = nullptr;
    HostEvents m_events;
    PriceFeedCoordinator m_prices;
};
