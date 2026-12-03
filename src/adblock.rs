use adblock::Engine as BraveAdblockEngine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request as AdblockRequest;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use url::Url;

use crate::navigation::{is_internal_url, registrable_domain};
use crate::storage::{
    BrowserSettings, CategoryBlockTotals, DailyBlockStat, is_safe_css_selector, recent_day_keys,
    today_day_key, unix_now,
};

const MAX_RECENT_BLOCKED: usize = 80;
const FILTER_DAT_FILENAME: &str = "ferrum_lists.dat";

const COMMUNITY_FILTER_LISTS: &[(&str, &str)] = &[
    ("EasyList", "https://easylist.to/easylist/easylist.txt"),
    (
        "EasyPrivacy",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
    (
        "Peter Lowe",
        "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext",
    ),
    (
        "Fanboy Cookies",
        "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt",
    ),
    (
        "URLhaus Malware",
        "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-online.txt",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockCategory {
    Ad,
    Tracker,
    Analytics,
    Social,
    Security,
    Popup,
    EasyList,
    Custom,
}

impl BlockCategory {
    pub fn label_es(&self) -> &'static str {
        match self {
            Self::Ad => "Publicidad",
            Self::Tracker => "Rastreador",
            Self::Analytics => "Analítica",
            Self::Social => "Social",
            Self::Security => "Malware/Minero",
            Self::Popup => "Popup",
            Self::EasyList => "EasyList",
            Self::Custom => "Personalizado",
        }
    }

    pub fn estimated_bytes_saved(&self) -> u64 {
        match self {
            Self::Ad | Self::EasyList => 42_000,
            Self::Tracker => 6_500,
            Self::Analytics => 19_000,
            Self::Social => 24_000,
            Self::Security => 65_000,
            Self::Popup => 85_000,
            Self::Custom => 22_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedEvent {
    pub tab_id: u64,
    pub domain: String,
    pub url: String,
    pub category: BlockCategory,
    pub category_label: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DomainBlockStat {
    pub domain: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryStat {
    pub key: String,
    pub label: String,
    pub count: u64,
    pub color: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PrivacyAnalyticsSnapshot {
    pub daily: Vec<DailyBlockStat>,
    pub top_domains: Vec<DomainBlockStat>,
    pub categories: Vec<CategoryStat>,
    pub estimated_time_saved_secs: u64,
}

#[derive(Debug, Clone)]
pub struct BlockDecision {
    pub domain: String,
    pub category: BlockCategory,
}

pub struct AdBlockEngine {
    enabled: bool,
    cosmetic_enabled: bool,
    block_cookie_banners: bool,
    anti_fingerprint: bool,
    block_popups: bool,
    twitch_discreet_ads: bool,
    builtin_domains: HashMap<&'static str, BlockCategory>,
    custom_blocked: HashSet<String>,
    allowlist: HashSet<String>,
    brave_engine: Option<BraveAdblockEngine>,
    community_rules_count: usize,
    total_blocked: AtomicU64,
    bytes_saved: AtomicU64,
    daily_stats: HashMap<String, (u64, u64)>,
    category_totals: CategoryBlockTotals,
    domain_totals: HashMap<String, u64>,
    tab_counts: HashMap<u64, u64>,
    tab_recent: HashMap<u64, VecDeque<BlockedEvent>>,
}

impl AdBlockEngine {
    pub fn new(settings: &BrowserSettings, filters_dir: &Path) -> Self {
        let mut builtin_domains = HashMap::with_capacity(380);

        for &d in AD_DOMAINS {
            builtin_domains.insert(d, BlockCategory::Ad);
        }
        for &d in TRACKER_DOMAINS {
            builtin_domains.insert(d, BlockCategory::Tracker);
        }
        for &d in ANALYTICS_DOMAINS {
            builtin_domains.insert(d, BlockCategory::Analytics);
        }
        for &d in SOCIAL_TRACKER_DOMAINS {
            builtin_domains.insert(d, BlockCategory::Social);
        }
        for &d in SECURITY_MALWARE_DOMAINS {
            builtin_domains.insert(d, BlockCategory::Security);
        }

        let custom_blocked = settings
            .custom_blocked_domains
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();

        let allowlist = settings
            .allowlisted_domains
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();

        // Fast-load cached binary FlatBuffer EasyList/EasyPrivacy snapshot if previously downloaded
        let mut brave_engine = None;
        let mut community_rules_count = 0;
        let dat_path = filters_dir.join(FILTER_DAT_FILENAME);
        if let Ok(bytes) = fs::read(&dat_path) {
            let mut engine = BraveAdblockEngine::default();
            if engine.deserialize(&bytes).is_ok() {
                brave_engine = Some(engine);
                community_rules_count = settings.filter_lists_rules_count;
            }
        }

        let mut daily_stats = HashMap::new();
        for d in &settings.daily_block_stats {
            if !d.day.is_empty() {
                daily_stats.insert(d.day.clone(), (d.blocked, d.bytes_saved));
            }
        }

        Self {
            enabled: settings.shield_enabled,
            cosmetic_enabled: settings.cosmetic_filtering,
            block_cookie_banners: settings.block_cookie_banners,
            anti_fingerprint: settings.anti_fingerprint,
            block_popups: settings.block_popups,
            twitch_discreet_ads: settings.twitch_discreet_ads,
            builtin_domains,
            custom_blocked,
            allowlist,
            brave_engine,
            community_rules_count,
            total_blocked: AtomicU64::new(settings.total_blocked_lifetime),
            bytes_saved: AtomicU64::new(settings.bytes_saved_lifetime),
            daily_stats,
            category_totals: settings.category_block_totals.clone(),
            domain_totals: settings.top_blocked_domains.clone(),
            tab_counts: HashMap::new(),
            tab_recent: HashMap::new(),
        }
    }

    pub fn install_brave_engine(&mut self, engine: BraveAdblockEngine, rules_count: usize) {
        self.brave_engine = Some(engine);
        self.community_rules_count = rules_count;
    }

    pub fn sync_from_settings(&mut self, settings: &BrowserSettings) {
        self.enabled = settings.shield_enabled;
        self.cosmetic_enabled = settings.cosmetic_filtering;
        self.block_cookie_banners = settings.block_cookie_banners;
        self.anti_fingerprint = settings.anti_fingerprint;
        self.block_popups = settings.block_popups;
        self.twitch_discreet_ads = settings.twitch_discreet_ads;
        self.custom_blocked = settings
            .custom_blocked_domains
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();
        self.allowlist = settings
            .allowlisted_domains
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();
    }

    pub fn has_community_lists(&self) -> bool {
        self.brave_engine.is_some()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn is_cosmetic_enabled(&self) -> bool {
        self.cosmetic_enabled
    }

    pub fn set_cosmetic_enabled(&mut self, enabled: bool) {
        self.cosmetic_enabled = enabled;
    }

    pub fn is_cookie_banners_blocked(&self) -> bool {
        self.block_cookie_banners
    }

    pub fn set_cookie_banners_blocked(&mut self, enabled: bool) {
        self.block_cookie_banners = enabled;
    }

    pub fn is_anti_fingerprint(&self) -> bool {
        self.anti_fingerprint
    }

    pub fn set_anti_fingerprint(&mut self, enabled: bool) {
        self.anti_fingerprint = enabled;
    }

    pub fn is_block_popups(&self) -> bool {
        self.block_popups
    }

    pub fn set_block_popups(&mut self, enabled: bool) {
        self.block_popups = enabled;
    }

    pub fn is_twitch_discreet(&self) -> bool {
        self.twitch_discreet_ads
    }

    pub fn set_twitch_discreet(&mut self, enabled: bool) {
        self.twitch_discreet_ads = enabled;
    }

    pub fn total_blocked(&self) -> u64 {
        self.total_blocked.load(Ordering::Relaxed)
    }

    pub fn bytes_saved(&self) -> u64 {
        self.bytes_saved.load(Ordering::Relaxed)
    }

    pub fn rules_count(&self) -> usize {
        self.builtin_domains.len()
            + self.custom_blocked.len()
            + URL_SUBSTRING_RULES.len()
            + self.community_rules_count
    }

    pub fn is_site_allowlisted(&self, host: &str) -> bool {
        let norm = normalize_domain(host);
        if norm.is_empty() {
            return false;
        }
        domain_matches_set(&norm, &self.allowlist)
    }

    pub fn toggle_site_allowlist(&mut self, host: &str) -> bool {
        let norm = normalize_domain(host);
        if norm.is_empty() {
            return false;
        }
        if self.allowlist.contains(&norm) {
            self.allowlist.remove(&norm);
            false
        } else {
            self.allowlist.insert(norm);
            true
        }
    }

    pub fn remove_allowlist_domain(&mut self, domain: &str) {
        let norm = normalize_domain(domain);
        self.allowlist.remove(&norm);
    }

    pub fn add_custom_blocked_domain(&mut self, domain: &str) -> bool {
        let norm = normalize_domain(domain);
        if norm.is_empty() {
            return false;
        }
        self.custom_blocked.insert(norm)
    }

    pub fn remove_custom_blocked_domain(&mut self, domain: &str) {
        let norm = normalize_domain(domain);
        self.custom_blocked.remove(&norm);
    }

    pub fn allowlisted_domains_sorted(&self) -> Vec<String> {
        let mut v: Vec<String> = self.allowlist.iter().cloned().collect();
        v.sort();
        v
    }

    pub fn custom_blocked_sorted(&self) -> Vec<String> {
        let mut v: Vec<String> = self.custom_blocked.iter().cloned().collect();
        v.sort();
        v
    }

    pub fn tab_blocked_count(&self, tab_id: u64) -> u64 {
        self.tab_counts.get(&tab_id).copied().unwrap_or(0)
    }

    pub fn tab_recent_events(&self, tab_id: u64) -> Vec<BlockedEvent> {
        self.tab_recent
            .get(&tab_id)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn reset_tab_stats(&mut self, tab_id: u64) {
        self.tab_counts.insert(tab_id, 0);
        if let Some(q) = self.tab_recent.get_mut(&tab_id) {
            q.clear();
        }
    }

    pub fn remove_tab_stats(&mut self, tab_id: u64) {
        self.tab_counts.remove(&tab_id);
        self.tab_recent.remove(&tab_id);
    }

    pub fn record_blocked(&mut self, tab_id: u64, url: &str, decision: &BlockDecision) {
        let est_bytes = decision.category.estimated_bytes_saved();
        self.total_blocked.fetch_add(1, Ordering::Relaxed);
        self.bytes_saved.fetch_add(est_bytes, Ordering::Relaxed);
        *self.tab_counts.entry(tab_id).or_insert(0) += 1;

        // Update 14-day rolling daily stats, category totals, and top tracker domains
        let day = today_day_key();
        let day_entry = self.daily_stats.entry(day).or_insert((0, 0));
        day_entry.0 += 1;
        day_entry.1 += est_bytes;

        match decision.category {
            BlockCategory::Ad => self.category_totals.ad += 1,
            BlockCategory::EasyList => self.category_totals.easylist += 1,
            BlockCategory::Tracker => self.category_totals.tracker += 1,
            BlockCategory::Analytics => self.category_totals.analytics += 1,
            BlockCategory::Social => self.category_totals.social += 1,
            BlockCategory::Security => self.category_totals.security += 1,
            BlockCategory::Popup => self.category_totals.popup += 1,
            BlockCategory::Custom => self.category_totals.custom += 1,
        }

        let norm_dom = normalize_domain(&decision.domain);
        if !norm_dom.is_empty() {
            *self.domain_totals.entry(norm_dom).or_insert(0) += 1;
            if self.domain_totals.len() > 80 {
                let mut pairs: Vec<(String, u64)> = self.domain_totals.drain().collect();
                pairs.sort_by_key(|a| std::cmp::Reverse(a.1));
                pairs.truncate(40);
                self.domain_totals = pairs.into_iter().collect();
            }
        }

        let queue = self
            .tab_recent
            .entry(tab_id)
            .or_insert_with(|| VecDeque::with_capacity(MAX_RECENT_BLOCKED));

        queue.push_front(BlockedEvent {
            tab_id,
            domain: decision.domain.clone(),
            url: truncate_url(url, 180),
            category: decision.category,
            category_label: decision.category.label_es().to_string(),
            timestamp: unix_now(),
        });

        while queue.len() > MAX_RECENT_BLOCKED {
            queue.pop_back();
        }
    }

    pub fn analytics_snapshot(&self) -> PrivacyAnalyticsSnapshot {
        let daily: Vec<DailyBlockStat> = recent_day_keys(7)
            .into_iter()
            .map(|day| {
                let (blocked, bytes_saved) = self.daily_stats.get(&day).copied().unwrap_or((0, 0));
                DailyBlockStat {
                    day,
                    blocked,
                    bytes_saved,
                }
            })
            .collect();

        let mut dom_pairs: Vec<(String, u64)> = self
            .domain_totals
            .iter()
            .map(|(k, &v)| (k.clone(), v))
            .collect();
        dom_pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let top_domains: Vec<DomainBlockStat> = dom_pairs
            .into_iter()
            .take(6)
            .map(|(domain, count)| DomainBlockStat { domain, count })
            .collect();

        let ads_total = self.category_totals.ad + self.category_totals.easylist;
        let categories: Vec<CategoryStat> = [
            ("ads", "Anuncios", ads_total, "#ff453a"),
            (
                "tracker",
                "Rastreadores",
                self.category_totals.tracker,
                "#ff9f0a",
            ),
            (
                "analytics",
                "Analítica",
                self.category_totals.analytics,
                "#64d2ff",
            ),
            ("social", "Social", self.category_totals.social, "#bf5af2"),
            (
                "security",
                "Malware/Minero",
                self.category_totals.security,
                "#ff2d55",
            ),
            ("popup", "Popups", self.category_totals.popup, "#ffb340"),
            (
                "custom",
                "Personalizado",
                self.category_totals.custom,
                "#e5e5ea",
            ),
        ]
        .into_iter()
        .filter(|(_, _, count, _)| *count > 0)
        .map(|(key, label, count, color)| CategoryStat {
            key: key.to_string(),
            label: label.to_string(),
            count,
            color: color.to_string(),
        })
        .collect();

        // Conservative ~50ms saved per blocked network ad/tracker request (network + JS parse)
        let estimated_time_saved_secs = (self.total_blocked() * 50) / 1000;

        PrivacyAnalyticsSnapshot {
            daily,
            top_domains,
            categories,
            estimated_time_saved_secs,
        }
    }

    pub fn export_persisted_stats(
        &self,
    ) -> (
        Vec<DailyBlockStat>,
        CategoryBlockTotals,
        HashMap<String, u64>,
    ) {
        let keep_days = recent_day_keys(14);
        let daily: Vec<DailyBlockStat> = keep_days
            .into_iter()
            .filter_map(|day| {
                self.daily_stats
                    .get(&day)
                    .copied()
                    .filter(|(b, _)| *b > 0)
                    .map(|(blocked, bytes_saved)| DailyBlockStat {
                        day,
                        blocked,
                        bytes_saved,
                    })
            })
            .collect();

        let mut doms: Vec<(String, u64)> = self
            .domain_totals
            .iter()
            .map(|(k, &v)| (k.clone(), v))
            .collect();
        doms.sort_by_key(|a| std::cmp::Reverse(a.1));
        doms.truncate(30);
        let top_domains = doms.into_iter().collect();

        (daily, self.category_totals.clone(), top_domains)
    }

    pub fn reset_privacy_stats(&mut self) {
        self.total_blocked.store(0, Ordering::Relaxed);
        self.bytes_saved.store(0, Ordering::Relaxed);
        self.daily_stats.clear();
        self.category_totals = CategoryBlockTotals::default();
        self.domain_totals.clear();
    }

    /// Returns domain-specific cosmetic CSS rules from Brave `adblock-rust` if loaded.
    pub fn url_cosmetic_css(&self, page_url: &str, host: Option<&str>) -> Option<String> {
        if !self.enabled || !self.cosmetic_enabled {
            return None;
        }
        if let Some(h) = host
            && self.is_site_allowlisted(h)
        {
            return None;
        }
        let engine = self.brave_engine.as_ref()?;
        let res = engine.url_cosmetic_resources(page_url);
        if res.hide_selectors.is_empty() {
            return None;
        }
        let mut css = String::new();
        for sel in res
            .hide_selectors
            .iter()
            .filter(|s| is_safe_css_selector(s))
            .take(180)
        {
            css.push_str(sel);
            css.push_str(" { display: none !important; visibility: hidden !important; }\n");
        }
        if css.is_empty() { None } else { Some(css) }
    }

    pub fn check_request(
        &self,
        request_url: &str,
        page_host: Option<&str>,
        resource_type: &str,
        is_main_document: bool,
    ) -> Option<BlockDecision> {
        if !self.enabled {
            return None;
        }

        if is_internal_url(request_url)
            || (!request_url.starts_with("http://") && !request_url.starts_with("https://"))
        {
            return None;
        }

        let parsed = Url::parse(request_url).ok()?;
        let req_host = parsed.host_str()?.to_ascii_lowercase();

        // Always block malware & cryptominers unless allowlisted
        if !domain_matches_set(&req_host, &self.allowlist)
            && self.match_builtin_domain(&req_host) == Some(BlockCategory::Security)
        {
            return Some(BlockDecision {
                domain: req_host,
                category: BlockCategory::Security,
            });
        }

        if let Some(site_host) = page_host
            && self.is_site_allowlisted(site_host)
        {
            return None;
        }

        if domain_matches_set(&req_host, &self.allowlist) {
            return None;
        }

        if is_main_document
            && let Some(site_host) = page_host
            && same_first_party(&req_host, site_host)
        {
            return None;
        }

        if domain_matches_set(&req_host, &self.custom_blocked) {
            return Some(BlockDecision {
                domain: req_host,
                category: BlockCategory::Custom,
            });
        }

        // Fast built-in domain match
        if let Some(category) = self.match_builtin_domain(&req_host) {
            // Never break top-level navigations or redirects to sites on tracker/analytics/social lists;
            // only block third-party ad iframes when browsing another site.
            if is_main_document {
                let is_third_party_ad_iframe = category == BlockCategory::Ad
                    && page_host
                        .map(|ph| !same_first_party(&req_host, ph))
                        .unwrap_or(false);
                if !is_third_party_ad_iframe {
                    return None;
                }
            }
            if category == BlockCategory::Social
                && let Some(site_host) = page_host
                && same_first_party(&req_host, site_host)
            {
                return None;
            }
            return Some(BlockDecision {
                domain: req_host,
                category,
            });
        }

        // Brave adblock-rust community engine (EasyList + EasyPrivacy + Peter Lowe + Fanboy Cookies)
        if !is_main_document && let Some(engine) = &self.brave_engine {
            let source_url = page_host
                .map(|h| format!("https://{h}/"))
                .unwrap_or_else(|| request_url.to_string());
            if let Ok(req) = AdblockRequest::new(request_url, &source_url, resource_type, "get") {
                let res = engine.check_network_request(&req);
                if res.should_block() {
                    return Some(BlockDecision {
                        domain: req_host,
                        category: BlockCategory::EasyList,
                    });
                }
            }
        }

        // URL substring rules fallback
        if !is_main_document {
            let lower_path_query = match parsed.query() {
                Some(q) => format!(
                    "{}?{}",
                    parsed.path().to_ascii_lowercase(),
                    q.to_ascii_lowercase()
                ),
                None => parsed.path().to_ascii_lowercase(),
            };
            let is_third_party = page_host
                .map(|ph| !same_first_party(&req_host, ph))
                .unwrap_or(true);

            for &(pattern, category, third_party_only) in URL_SUBSTRING_RULES {
                if third_party_only && !is_third_party {
                    continue;
                }
                if lower_path_query.contains(pattern) {
                    return Some(BlockDecision {
                        domain: req_host,
                        category,
                    });
                }
            }
        }

        None
    }

    fn match_builtin_domain(&self, host: &str) -> Option<BlockCategory> {
        let mut current = host;
        loop {
            if let Some(&cat) = self.builtin_domains.get(current) {
                return Some(cat);
            }
            let idx = current.find('.')?;
            current = &current[idx + 1..];
        }
    }
}

/// Downloads EasyList, EasyPrivacy, Peter Lowe & Fanboy Cookie lists over HTTPS,
/// compiles them into an optimized Brave `adblock::Engine`, and saves a fast `.dat` cache.
pub fn download_and_compile_filter_lists(
    filters_dir: PathBuf,
) -> Result<(BraveAdblockEngine, usize, usize), String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(35)))
        .build();
    let agent: ureq::Agent = config.into();

    let mut filter_set = FilterSet::new(false);
    let mut loaded_sources = 0usize;
    let mut approx_rules = 0usize;

    for &(_name, list_url) in COMMUNITY_FILTER_LISTS {
        let resp = agent
            .get(list_url)
            .header(
                "User-Agent",
                concat!("FerrumBrowser/", env!("CARGO_PKG_VERSION")),
            )
            .call();
        if let Ok(mut response) = resp
            && let Ok(text) = response
                .body_mut()
                .with_config()
                .limit(45 * 1024 * 1024)
                .read_to_string()
        {
            let count = text
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('!') && !t.starts_with('[')
                })
                .count();
            if count > 50 {
                filter_set.add_filter_list(text, ParseOptions::default());
                loaded_sources += 1;
                approx_rules += count;
            }
        }
    }

    if loaded_sources == 0 {
        return Err(
            "No se pudo descargar ninguna lista de filtros. Verifica tu conexión.".to_string(),
        );
    }

    let engine = BraveAdblockEngine::new_with_filter_set(filter_set);
    let serialized = engine.serialize();
    let _ = fs::create_dir_all(&filters_dir);
    let dat_path = filters_dir.join(FILTER_DAT_FILENAME);
    let tmp = filters_dir.join(format!("{FILTER_DAT_FILENAME}.{}.tmp", std::process::id()));
    if fs::write(&tmp, &serialized).is_ok() && fs::rename(&tmp, &dat_path).is_err() {
        let _ = fs::write(&dat_path, &serialized);
        let _ = fs::remove_file(&tmp);
    }

    Ok((engine, approx_rules, loaded_sources))
}

pub fn normalize_domain(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let host = s.split('/').next().unwrap_or(s);
    let host = host.split(':').next().unwrap_or(host);
    host.trim_start_matches("www.")
        .trim_matches('.')
        .to_string()
}

fn domain_matches_set(host: &str, set: &HashSet<String>) -> bool {
    if set.is_empty() {
        return false;
    }
    let clean = host.trim_start_matches("www.");
    let mut current = clean;
    loop {
        if set.contains(current) {
            return true;
        }
        match current.find('.') {
            Some(idx) => current = &current[idx + 1..],
            None => return false,
        }
    }
}

fn same_registrable_domain(host_a: &str, host_b: &str) -> bool {
    if host_a.eq_ignore_ascii_case(host_b) {
        return true;
    }
    match (registrable_domain(host_a), registrable_domain(host_b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Treats known sibling first-party domains (e.g. `x.com` / `twitter.com` / `twimg.com` / `t.co`,
/// or `instagram.com` / `facebook.com`) as first-party so sites never break their own assets/redirects.
fn same_first_party(host_a: &str, host_b: &str) -> bool {
    if same_registrable_domain(host_a, host_b) {
        return true;
    }
    const FIRST_PARTY_GROUPS: &[&[&str]] = &[
        &["x.com", "twitter.com", "twimg.com", "t.co"],
        &[
            "facebook.com",
            "fbcdn.net",
            "instagram.com",
            "threads.net",
            "whatsapp.com",
            "messenger.com",
            "meta.com",
        ],
        &[
            "google.com",
            "gstatic.com",
            "googleapis.com",
            "googleusercontent.com",
            "youtube.com",
            "ytimg.com",
            "googlevideo.com",
        ],
        &[
            "microsoft.com",
            "live.com",
            "office.com",
            "microsoftonline.com",
            "bing.com",
        ],
        &["twitch.tv", "jtvnw.net", "ttvnw.net"],
        &[
            "reddit.com",
            "redd.it",
            "redditstatic.com",
            "redditmedia.com",
        ],
    ];
    let (Some(a), Some(b)) = (registrable_domain(host_a), registrable_domain(host_b)) else {
        return false;
    };
    FIRST_PARTY_GROUPS
        .iter()
        .any(|g| g.contains(&a.as_str()) && g.contains(&b.as_str()))
}

fn truncate_url(url: &str, max: usize) -> String {
    if url.len() <= max {
        url.to_string()
    } else {
        let mut s: String = url.chars().take(max.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

/// Builds the unified page initialization script with an unguessable per-session nonce
/// trapped inside a private IIFE closure so untrusted webpage scripts can NEVER forge
/// Element Picker or Login Detection messages back to Rust.
pub fn build_page_init_script(bridge_nonce: &str) -> String {
    PAGE_SHIELD_AND_TOOLS_INIT_SCRIPT.replace("__FERRUM_BRIDGE_NONCE__", bridge_nonce)
}

/// Unified initialization script injected into content tabs:
/// 1) Cosmetic ad-hiding CSS + dynamic EasyList CSS + persistent Element Picker CSS
/// 2) Automatic Cookie Consent / GDPR banner dismissal & scroll-lock rescue
/// 3) Anti-fingerprinting + GPC + anti-beacon guard
/// 4) In-page Find engine
/// 5) Smart OLED Dark Mode + Apple Focus Reader Mode
/// 6) 1-Click Picture-in-Picture (PiP) + On-Demand Vault Credential Autofill
/// 7) Visual Element Picker (uBlock-style) + Automatic Login Capture prompt
pub const PAGE_SHIELD_AND_TOOLS_INIT_SCRIPT: &str = r#"
(function() {
  if (window.__ferrumInjected) return;
  window.__ferrumInjected = true;
  if (location.hostname === 'ferrum.localhost') return;
  const IS_TOP = (window.top === window);
  const __FERRUM_NONCE = "__FERRUM_BRIDGE_NONCE__";
  const __rawIpc = (IS_TOP && window.ipc && typeof window.ipc.postMessage === 'function')
    ? window.ipc.postMessage.bind(window.ipc)
    : null;
  const __jsonStr = JSON.stringify;
  const postBridge = (payload) => {
    if (!IS_TOP || !__rawIpc) return;
    try {
      const msg = { __ferrum_bridge_nonce: __FERRUM_NONCE };
      for (const k of Object.keys(payload)) msg[k] = payload[k];
      __rawIpc(__jsonStr(msg));
    } catch (_) {}
  };

  // --- 1. COSMETIC AD HIDING ---
  const COSMETIC_CSS = `
    ins.adsbygoogle,
    [id^="google_ads_iframe"],
    [id^="div-gpt-ad"],
    [data-ad-slot],
    [data-ad-unit],
    [data-google-query-id],
    .adsbygoogle,
    .ad-banner,
    .ad-container,
    .ad-wrapper,
    .ad-slot,
    .advertisement,
    .sponsored-ad,
    .sponsored-content,
    .taboola-widget,
    #taboola-below-article-thumbnails,
    .OUTBRAIN,
    [class*="outbrain"]:not(html):not(body),
    [id*="taboola"]:not(html):not(body),
    iframe[src*="doubleclick.net"],
    iframe[src*="googlesyndication.com"],
    iframe[src*="adnxs.com"],
    iframe[src*="criteo."],
    iframe[src*="amazon-adsystem.com"],
    ytd-ad-slot-renderer,
    ytd-display-ad-renderer,
    ytd-promoted-sparkles-web-renderer,
    #player-ads,
    .ytp-ad-overlay-container,
    .ytp-ad-text-overlay {
      display: none !important;
      visibility: hidden !important;
      height: 0 !important;
      min-height: 0 !important;
      max-height: 0 !important;
      overflow: hidden !important;
      pointer-events: none !important;
    }
  `;

  const COOKIE_BANNER_CSS = `
    #onetrust-consent-sdk, #onetrust-banner-sdk, .onetrust-pc-dark-filter,
    #didomi-host, .didomi-popup-container, .didomi-notice-popup,
    #CybotCookiebotDialog, #CybotCookiebotDialogBodyUnderlay,
    .qc-cmp2-container, #qc-cmp2-main,
    [id^="sp_message_container"],
    #usercentrics-root, #truste-consent-track,
    .fc-consent-root, .fc-dialog-overlay,
    #cookie-banner:not(html):not(body):not(main),
    #cookie-consent:not(html):not(body):not(main),
    #cookieBanner:not(html):not(body):not(main),
    .cookie-banner:not(html):not(body):not(main),
    .cookie-consent-banner:not(html):not(body):not(main),
    .gdpr-banner:not(html):not(body):not(main),
    [role="dialog"][aria-label*="cookie" i]:not(html):not(body):not(main) {
      display: none !important;
      visibility: hidden !important;
      opacity: 0 !important;
      pointer-events: none !important;
    }
  `;

  function applyStyle(id, css, enabled) {
    const existing = document.getElementById(id);
    if (!enabled) { if (existing) existing.remove(); return; }
    if (existing) { existing.textContent = css; return; }
    const st = document.createElement('style');
    st.id = id;
    st.textContent = css;
    (document.head || document.documentElement).appendChild(st);
  }

  window.__ferrumSetCosmetic = function(enabled) {
    window.__ferrumCosmeticDisabled = !enabled;
    applyStyle('__ferrum_cosmetic_style', COSMETIC_CSS, !!enabled);
  };

  window.__ferrumInjectExtraCosmetic = function(css) {
    if (!css || window.__ferrumCosmeticDisabled) return;
    applyStyle('__ferrum_easylist_cosmetic', css, true);
  };

  window.__ferrumSetUserCosmetic = function(css) {
    applyStyle('__ferrum_user_cosmetic', css || '', !!(css && css.trim()));
  };

  window.__ferrumSetCookieBlock = function(enabled) {
    window.__ferrumCookieBlockDisabled = !enabled;
    applyStyle('__ferrum_cookie_style', COOKIE_BANNER_CSS, !!enabled);
    if (enabled && document.body) {
      const unlock = () => {
        if (document.body.style.overflow === 'hidden' && document.querySelector('#onetrust-consent-sdk, #didomi-host, .fc-consent-root, .qc-cmp2-container')) {
          document.body.style.overflow = '';
          document.documentElement.style.overflow = '';
        }
      };
      setTimeout(unlock, 600);
    }
  };

  // --- 2. PRIVACY HARDENING (GPC + ANTI-BEACON + FINGERPRINT GUARD + LINK PING STRIP) ---
  window.__ferrumAntiFpEnabled = true;
  try {
    Object.defineProperty(navigator, 'globalPrivacyControl', { get: () => true, configurable: true });
    Object.defineProperty(navigator, 'doNotTrack', { get: () => '1', configurable: true });
    const origCores = navigator.hardwareConcurrency || 4;
    const normCores = origCores >= 8 ? 8 : 4;
    Object.defineProperty(navigator, 'hardwareConcurrency', {
      get: () => (window.__ferrumAntiFpEnabled ? normCores : origCores),
      configurable: true
    });
    if ('deviceMemory' in navigator) {
      const origMem = navigator.deviceMemory;
      Object.defineProperty(navigator, 'deviceMemory', {
        get: () => (window.__ferrumAntiFpEnabled ? 8 : origMem),
        configurable: true
      });
    }
    if (typeof navigator.getBattery === 'function') {
      const origBattery = navigator.getBattery.bind(navigator);
      navigator.getBattery = function() {
        if (window.__ferrumAntiFpEnabled) {
          return Promise.resolve({
            charging: true, chargingTime: 0, dischargingTime: Infinity, level: 1.0,
            addEventListener() {}, removeEventListener() {}
          });
        }
        return origBattery();
      };
    }
    if (typeof navigator.sendBeacon === 'function') {
      const origBeacon = navigator.sendBeacon.bind(navigator);
      const BLOCK_RE = /(doubleclick|googlesyndication|google-analytics|googletagmanager|facebook\.com\/tr|clarity\.ms|hotjar|mixpanel|segment\.io|amplitude|datadoghq|nr-data|scorecardresearch|quantserve|\/g\/collect|\/telemetry\/)/i;
      navigator.sendBeacon = function(url, data) {
        if (window.__ferrumAntiFpEnabled && typeof url === 'string' && BLOCK_RE.test(url)) {
          return true;
        }
        return origBeacon(url, data);
      };
    }
    document.addEventListener('click', (e) => {
      if (!window.__ferrumAntiFpEnabled) return;
      const a = e.target && e.target.closest ? e.target.closest('a[ping]') : null;
      if (a) a.removeAttribute('ping');
    }, { capture: true, passive: true });
  } catch (_) {}

  window.__ferrumSetAntiFp = function(enabled) {
    window.__ferrumAntiFpEnabled = !!enabled;
  };

  // --- 3. IN-PAGE FIND ENGINE (Zero-DOM-Mutation CSS Custom Highlight API + Fallback) ---
  const HAS_HIGHLIGHT_API = (typeof CSS !== 'undefined' && CSS.highlights && typeof Highlight === 'function');
  let findRanges = [];
  let findMarks = [];
  let findIndex = -1;
  let lastFindKey = '';

  function ensureFindStyle() {
    if (document.getElementById('__ferrum_find_style')) return;
    const st = document.createElement('style');
    st.id = '__ferrum_find_style';
    st.textContent = `
      ::highlight(ferrum-find) { background-color: rgba(255, 214, 10, 0.38); color: inherit; }
      ::highlight(ferrum-find-active) { background-color: #ff9f0a; color: #000; }
      mark.__ferrum_find { background: rgba(255, 214, 10, 0.38) !important; color: inherit !important; border-radius: 3px; padding: 0 1px; }
      mark.__ferrum_find.__ferrum_find_active { background: #ff9f0a !important; color: #000 !important; box-shadow: 0 0 0 2px rgba(255, 159, 10, 0.45); }
    `;
    (document.head || document.documentElement).appendChild(st);
  }

  window.__ferrumFindClear = function() {
    if (HAS_HIGHLIGHT_API) {
      try {
        CSS.highlights.delete('ferrum-find');
        CSS.highlights.delete('ferrum-find-active');
      } catch (_) {}
      findRanges = [];
    }
    for (const m of findMarks) {
      const p = m.parentNode;
      if (p) {
        p.replaceChild(document.createTextNode(m.textContent || ''), m);
        p.normalize();
      }
    }
    findMarks = [];
    findIndex = -1;
    lastFindKey = '';
    return __jsonStr({ current: 0, total: 0 });
  };

  window.__ferrumFind = function(query, caseSensitive, step) {
    const q = String(query || '');
    if (!q) return window.__ferrumFindClear();
    ensureFindStyle();
    const key = (caseSensitive ? '1:' : '0:') + q;
    const skip = new Set(['SCRIPT','STYLE','NOSCRIPT','TEXTAREA','INPUT','SELECT','IFRAME','SVG']);

    if (HAS_HIGHLIGHT_API) {
      if (key !== lastFindKey) {
        window.__ferrumFindClear();
        lastFindKey = key;
        const needle = caseSensitive ? q : q.toLowerCase();
        const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
        let n;
        while ((n = walker.nextNode())) {
          const text = n.nodeValue;
          const parent = n.parentElement;
          if (!text || !parent || skip.has(parent.tagName)) continue;
          if (parent.offsetParent === null && parent.tagName !== 'BODY') continue;
          const hay = caseSensitive ? text : text.toLowerCase();
          let pos = 0, idx;
          while ((idx = hay.indexOf(needle, pos)) !== -1) {
            const r = document.createRange();
            r.setStart(n, idx);
            r.setEnd(n, idx + q.length);
            findRanges.push(r);
            pos = idx + q.length;
            if (findRanges.length >= 2500) break;
          }
          if (findRanges.length >= 2500) break;
        }
        if (findRanges.length) {
          CSS.highlights.set('ferrum-find', new Highlight(...findRanges));
          findIndex = 0;
        } else {
          findIndex = -1;
        }
      } else if (findRanges.length) {
        findIndex = (findIndex + (step || 1) + findRanges.length) % findRanges.length;
      }

      if (findIndex >= 0 && findRanges[findIndex]) {
        const activeRange = findRanges[findIndex];
        CSS.highlights.set('ferrum-find-active', new Highlight(activeRange));
        const el = activeRange.startContainer && activeRange.startContainer.parentElement;
        if (el && el.scrollIntoView) {
          el.scrollIntoView({ behavior: 'smooth', block: 'center', inline: 'nearest' });
        }
      } else {
        CSS.highlights.delete('ferrum-find-active');
      }
      return __jsonStr({ current: findRanges.length ? findIndex + 1 : 0, total: findRanges.length });
    }

    if (key !== lastFindKey) {
      window.__ferrumFindClear();
      lastFindKey = key;
      const needle = caseSensitive ? q : q.toLowerCase();
      const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
      const nodes = [];
      let n;
      while ((n = walker.nextNode())) {
        if (!n.nodeValue || !n.parentElement) continue;
        if (skip.has(n.parentElement.tagName)) continue;
        if (n.parentElement.closest('#__ferrum_reader_overlay')) continue;
        nodes.push(n);
      }
      for (const node of nodes) {
        const text = node.nodeValue;
        const hay = caseSensitive ? text : text.toLowerCase();
        if (!hay.includes(needle)) continue;
        const frag = document.createDocumentFragment();
        let pos = 0;
        let idx;
        while ((idx = hay.indexOf(needle, pos)) !== -1) {
          if (idx > pos) frag.appendChild(document.createTextNode(text.slice(pos, idx)));
          const mark = document.createElement('mark');
          mark.className = '__ferrum_find';
          mark.textContent = text.slice(idx, idx + q.length);
          frag.appendChild(mark);
          findMarks.push(mark);
          pos = idx + q.length;
        }
        if (pos < text.length) frag.appendChild(document.createTextNode(text.slice(pos)));
        node.parentNode && node.parentNode.replaceChild(frag, node);
      }
      findIndex = findMarks.length ? 0 : -1;
    } else if (findMarks.length) {
      findIndex = (findIndex + (step || 1) + findMarks.length) % findMarks.length;
    }

    findMarks.forEach((m, i) => m.classList.toggle('__ferrum_find_active', i === findIndex));
    if (findIndex >= 0 && findMarks[findIndex]) {
      findMarks[findIndex].scrollIntoView({ behavior: 'smooth', block: 'center', inline: 'nearest' });
    }
    return __jsonStr({ current: findMarks.length ? findIndex + 1 : 0, total: findMarks.length });
  };

  // --- 4. SMART OLED DARK MODE ---
  window.__ferrumToggleForceDark = function() {
    const existing = document.getElementById('__ferrum_force_dark');
    if (existing) { existing.remove(); return 'false'; }
    const st = document.createElement('style');
    st.id = '__ferrum_force_dark';
    st.textContent = `
      html { filter: invert(0.94) hue-rotate(180deg) !important; background: #000 !important; }
      img, video, picture, canvas, svg, iframe, [style*="background-image"] {
        filter: invert(1) hue-rotate(180deg) !important;
      }
    `;
    (document.head || document.documentElement).appendChild(st);
    return 'true';
  };

  // --- 5. APPLE SAFARI FOCUS READER MODE (TrustedHTML-safe DOM construction) ---
  let activeReaderClose = null;
  window.__ferrumToggleReader = function() {
    if (!IS_TOP) return 'false';
    if (activeReaderClose && document.getElementById('__ferrum_reader_overlay')) {
      activeReaderClose();
      return 'false';
    }
    const existing = document.getElementById('__ferrum_reader_overlay');
    if (existing) { existing.remove(); document.documentElement.style.overflow = ''; return 'false'; }

    const candidates = Array.from(document.querySelectorAll('article, main, [role="main"], .post-content, .article-body, .entry-content'));
    let best = null, bestScore = 0;
    for (const el of candidates) {
      const len = (el.innerText || '').trim().length;
      if (len > bestScore) { bestScore = len; best = el; }
    }
    if (!best || bestScore < 200) best = document.body;

    const blocks = [], seen = new Set();
    best.querySelectorAll('h1, h2, h3, h4, p, blockquote, pre, ul, ol').forEach(el => {
      if (el.closest('nav, header, footer, aside, form, [role="navigation"]')) return;
      const txt = (el.innerText || '').trim();
      if (txt.length < 25 && !/^H[1-4]$/.test(el.tagName)) return;
      if (seen.has(txt)) return;
      seen.add(txt);
      blocks.push({ tag: el.tagName.toLowerCase(), text: txt });
    });

    const wordCount = blocks.reduce((acc, b) => acc + b.text.split(/\s+/).length, 0);
    const readMins = Math.max(1, Math.round(wordCount / 220));
    const title = document.querySelector('h1')?.innerText?.trim() || document.title || location.hostname;

    const overlay = document.createElement('div');
    overlay.id = '__ferrum_reader_overlay';
    overlay.dataset.theme = 'obsidian';

    const st = document.createElement('style');
    st.textContent = `
      #__ferrum_reader_overlay {
        position: fixed; inset: 0; z-index: 2147483647; overflow-y: auto;
        background: #060608; color: #ececf1;
        font-family: -apple-system, BlinkMacSystemFont, "New York", Georgia, serif;
        padding: 0 24px 96px;
      }
      #__ferrum_reader_overlay[data-theme="sepia"] { background: #191611; color: #e8dcc8; }
      #__ferrum_reader_overlay[data-theme="light"] { background: #fbfbfd; color: #1d1d1f; }
      .__fr_prog {
        position: fixed; top: 0; left: 0; height: 2px; width: 0%;
        background: rgba(255,255,255,0.65); z-index: 2147483647; transition: width 80ms linear;
      }
      .__fr_bar {
        position: sticky; top: 0; max-width: 700px; margin: 0 auto 36px;
        padding: 14px 0; display: flex; align-items: center; justify-content: space-between;
        gap: 8px; flex-wrap: wrap;
        background: inherit; border-bottom: 1px solid rgba(128,128,128,0.18);
        font-family: -apple-system, "Segoe UI", system-ui, sans-serif; font-size: 12px;
      }
      .__fr_controls { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
      .__fr_btn {
        border: 1px solid rgba(128,128,128,0.24); background: rgba(128,128,128,0.1);
        color: inherit; border-radius: 999px; padding: 5px 11px; cursor: pointer;
        font-family: inherit; font-size: 12px; font-weight: 500;
      }
      .__fr_btn:hover { background: rgba(128,128,128,0.22); }
      .__fr_btn.speaking { background: rgba(48,209,88,0.22); border-color: rgba(48,209,88,0.5); }
      .__fr_article { max-width: 660px; margin: 0 auto; font-size: 19px; line-height: 1.75; }
      .__fr_article h1 { font-size: 34px; line-height: 1.2; margin: 0 0 10px; letter-spacing: -0.02em; }
      .__fr_meta { font-family: -apple-system, "Segoe UI", sans-serif; font-size: 12.5px; opacity: 0.55; margin-bottom: 32px; }
      .__fr_article h2, .__fr_article h3 { margin: 28px 0 12px; line-height: 1.3; }
      .__fr_article p { margin: 0 0 18px; }
      .__fr_article blockquote { margin: 20px 0; padding: 6px 18px; border-left: 3px solid rgba(128,128,128,0.45); opacity: 0.85; font-style: italic; }
      .__fr_article pre { background: rgba(128,128,128,0.12); padding: 14px; border-radius: 10px; overflow-x: auto; font-family: Consolas, monospace; font-size: 14px; }
    `;

    const progEl = document.createElement('div');
    progEl.className = '__fr_prog';

    const bar = document.createElement('div');
    bar.className = '__fr_bar';
    const brand = document.createElement('span');
    brand.style.cssText = 'opacity:0.65;font-weight:500;';
    brand.textContent = 'Modo Lectura';
    const controls = document.createElement('div');
    controls.className = '__fr_controls';

    const mkBtn = (label, titleAttr) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = '__fr_btn';
      b.textContent = label;
      if (titleAttr) b.title = titleAttr;
      controls.appendChild(b);
      return b;
    };

    const ttsBtn = mkBtn('Escuchar', 'Leer artículo en voz alta');
    const smBtn = mkBtn('A-');
    const lgBtn = mkBtn('A+');
    const thObsBtn = mkBtn('Negro');
    const thSepBtn = mkBtn('Sepia');
    const thLgtBtn = mkBtn('Claro');
    const closeBtn = mkBtn('Cerrar');
    bar.append(brand, controls);

    const art = document.createElement('article');
    art.className = '__fr_article';
    const h1 = document.createElement('h1');
    h1.textContent = title;
    const meta = document.createElement('div');
    meta.className = '__fr_meta';
    meta.textContent = `${location.hostname} · ~${readMins} min de lectura · ${wordCount} palabras`;
    art.append(h1, meta);

    if (!blocks.length) {
      const p = document.createElement('p');
      p.textContent = (best.innerText || '').trim().slice(0, 12000) || 'No se detectó texto legible.';
      art.appendChild(p);
    } else {
      for (const b of blocks) {
        const node = document.createElement(b.tag === 'h1' ? 'h2' : b.tag);
        node.textContent = b.text;
        art.appendChild(node);
      }
    }

    overlay.append(st, progEl, bar, art);

    let fontSize = 19;
    let isSpeaking = false;
    overlay.addEventListener('scroll', () => {
      const max = Math.max(1, overlay.scrollHeight - overlay.clientHeight);
      progEl.style.width = Math.min(100, Math.round((overlay.scrollTop / max) * 100)) + '%';
    });
    const stopSpeech = () => {
      try { window.speechSynthesis && window.speechSynthesis.cancel(); } catch (_) {}
      isSpeaking = false;
      ttsBtn.textContent = 'Escuchar';
      ttsBtn.classList.remove('speaking');
    };
    ttsBtn.onclick = () => {
      if (!('speechSynthesis' in window)) return;
      if (isSpeaking) { stopSpeech(); return; }
      const fullText = title + '. ' + blocks.map(b => b.text).join(' ').slice(0, 16000);
      const utt = new SpeechSynthesisUtterance(fullText);
      utt.lang = document.documentElement.lang || 'es-ES';
      utt.onend = stopSpeech;
      utt.onerror = stopSpeech;
      isSpeaking = true;
      ttsBtn.textContent = 'Detener';
      ttsBtn.classList.add('speaking');
      window.speechSynthesis.cancel();
      window.speechSynthesis.speak(utt);
    };
    smBtn.onclick = () => { fontSize = Math.max(14, fontSize - 2); art.style.fontSize = fontSize + 'px'; };
    lgBtn.onclick = () => { fontSize = Math.min(28, fontSize + 2); art.style.fontSize = fontSize + 'px'; };
    thObsBtn.onclick = () => { overlay.dataset.theme = 'obsidian'; };
    thSepBtn.onclick = () => { overlay.dataset.theme = 'sepia'; };
    thLgtBtn.onclick = () => { overlay.dataset.theme = 'light'; };

    function onEsc(e) {
      if (e.key === 'Escape') close();
    }
    function close() {
      window.removeEventListener('keydown', onEsc);
      activeReaderClose = null;
      stopSpeech();
      overlay.remove();
      document.documentElement.style.overflow = '';
    }
    activeReaderClose = close;
    closeBtn.onclick = close;
    window.addEventListener('keydown', onEsc);

    document.documentElement.style.overflow = 'hidden';
    document.body.appendChild(overlay);
    return 'true';
  };

  // --- 6. 1-CLICK PICTURE-IN-PICTURE ---
  window.__ferrumTogglePiP = function() {
    try {
      if (document.pictureInPictureElement) {
        document.exitPictureInPicture();
        return 'exited';
      }
      const videos = Array.from(document.querySelectorAll('video'))
        .filter(v => v.readyState >= 1 && v.offsetWidth > 60 && v.offsetHeight > 60)
        .sort((a, b) => (b.paused ? 0 : 1e9) - (a.paused ? 0 : 1e9) + (b.offsetWidth * b.offsetHeight - a.offsetWidth * a.offsetHeight));
      if (!videos.length) return 'no_video';
      const v = videos[0];
      v.disablePictureInPicture = false;
      v.requestPictureInPicture();
      return 'entered';
    } catch (_) {
      return 'error';
    }
  };

  // --- 7. VISUAL ELEMENT PICKER (uBlock Origin style — Top Frame Only) ---
  window.__ferrumStartElementPicker = function() {
    if (!IS_TOP || window.__ferrumPickerActive) return;
    window.__ferrumPickerActive = true;

    const hl = document.createElement('div');
    hl.id = '__ferrum_picker_hl';
    Object.assign(hl.style, {
      position: 'fixed', pointerEvents: 'none', zIndex: '2147483646',
      border: '2px solid #ff453a', background: 'rgba(255, 69, 58, 0.16)',
      borderRadius: '4px', transition: 'all 40ms ease-out', display: 'none'
    });

    const tip = document.createElement('div');
    tip.id = '__ferrum_picker_tip';
    Object.assign(tip.style, {
      position: 'fixed', bottom: '16px', left: '50%', transform: 'translateX(-50%)',
      zIndex: '2147483647', background: '#0c0c10', color: '#fff',
      border: '1px solid rgba(255,255,255,0.2)', borderRadius: '999px',
      padding: '8px 16px', fontFamily: '-apple-system, Segoe UI, sans-serif',
      fontSize: '12px', boxShadow: '0 8px 28px rgba(0,0,0,0.75)',
      pointerEvents: 'none', maxWidth: '80vw', whiteSpace: 'nowrap',
      overflow: 'hidden', textOverflow: 'ellipsis'
    });
    tip.textContent = 'Selector de Escudo · Haz clic en un elemento para ocultarlo · Esc para cancelar';

    document.documentElement.appendChild(hl);
    document.documentElement.appendChild(tip);

    let currentTarget = null;

    function buildSelector(el) {
      if (!el || el === document.body || el === document.documentElement) return '';
      if (el.id && /^[a-zA-Z][\w-]{1,50}$/.test(el.id)) {
        return '#' + CSS.escape(el.id);
      }
      const tag = el.tagName.toLowerCase();
      const classes = Array.from(el.classList || [])
        .filter(c => c.length >= 2 && c.length <= 40 && !/^(active|open|show|visible|focus|hover|ng-|css-)/.test(c))
        .slice(0, 2);
      if (classes.length) {
        const candidate = tag + '.' + classes.map(c => CSS.escape(c)).join('.');
        try {
          if (document.querySelectorAll(candidate).length <= 12) return candidate;
        } catch (_) {}
      }
      const parts = [];
      let node = el;
      for (let d = 0; d < 4 && node && node.nodeType === 1 && node !== document.body; d++) {
        let seg = node.tagName.toLowerCase();
        if (node.id && /^[a-zA-Z][\w-]{1,40}$/.test(node.id)) {
          parts.unshift('#' + CSS.escape(node.id));
          break;
        }
        const p = node.parentElement;
        if (p) {
          const same = Array.from(p.children).filter(c => c.tagName === node.tagName);
          if (same.length > 1) {
            seg += ':nth-of-type(' + (same.indexOf(node) + 1) + ')';
          }
        }
        parts.unshift(seg);
        node = p;
      }
      return parts.join(' > ');
    }

    function cleanup() {
      window.__ferrumPickerActive = false;
      hl.remove();
      tip.remove();
      document.removeEventListener('mousemove', onMove, true);
      document.removeEventListener('click', onClick, true);
      document.removeEventListener('keydown', onKey, true);
    }

    function onMove(e) {
      const el = document.elementFromPoint(e.clientX, e.clientY);
      if (!el || el === hl || el === tip || el === document.body || el === document.documentElement) return;
      currentTarget = el;
      const r = el.getBoundingClientRect();
      hl.style.display = 'block';
      hl.style.left = r.left + 'px';
      hl.style.top = r.top + 'px';
      hl.style.width = Math.max(4, r.width) + 'px';
      hl.style.height = Math.max(4, r.height) + 'px';
      const sel = buildSelector(el);
      tip.textContent = 'Bloquear: ' + (sel || el.tagName.toLowerCase()) + ' · Esc para cancelar';
    }

    function onClick(e) {
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      const target = currentTarget || e.target;
      const sel = buildSelector(target);
      cleanup();
      if (sel) {
        try { target.style.setProperty('display', 'none', 'important'); } catch (_) {}
        postBridge({ kind: 'element_picked', selector: sel });
      }
    }

    function onKey(e) {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        cleanup();
      }
    }

    document.addEventListener('mousemove', onMove, true);
    document.addEventListener('click', onClick, true);
    document.addEventListener('keydown', onKey, true);
  };

  // --- 8. AUTOMATIC LOGIN FORM DETECTION (Top Frame + Trusted Gesture + HTTPS Only) ---
  if (IS_TOP) {
    let lastReportedLogin = '';
    function captureLoginFromRoot(root) {
      try {
        const isSecure = location.protocol === 'https:' || location.hostname === 'localhost' || location.hostname === '127.0.0.1';
        if (!location.hostname || !isSecure) return;
        const scope = root && root.querySelectorAll ? root : document;
        const pw = Array.from(scope.querySelectorAll('input[type="password"]'))
          .find(el => el.value && el.value.length >= 3);
        if (!pw) return;
        const form = pw.closest('form') || document;
        const userEl = Array.from(form.querySelectorAll('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input[autocomplete="username"]'))
          .find(el => el !== pw && el.value && el.value.trim().length > 0);
        const username = userEl ? userEl.value.trim() : '';
        const password = pw.value;
        const sig = location.hostname + '|' + username + '|' + password.length;
        if (sig === lastReportedLogin) return;
        lastReportedLogin = sig;
        postBridge({
          kind: 'login_detected',
          username,
          password
        });
      } catch (_) {}
    }

    document.addEventListener('submit', (e) => {
      if (!e.isTrusted) return;
      captureLoginFromRoot(e.target);
    }, true);
    document.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Enter' && e.target && e.target.type === 'password' && e.target.value) {
        captureLoginFromRoot(e.target.closest('form') || document);
      }
    }, true);
  }

  // --- 10. ISOLATED HOVER LINK PREVIEW & BOTTOM-RIGHT TOAST OVERLAY (Top Frame Only) ---
  if (window.top === window) {
    let uiShadow = null;
    let linkBar = null;
    let linkText = null;
    let toastBox = null;
    let toastHideTimer = null;
    let linkShowTimer = null;

    function ensureOverlayHost() {
      if (uiShadow && document.documentElement.contains(uiShadow.__host)) return true;
      if (!document.documentElement) return false;
      const host = document.createElement('div');
      host.setAttribute('data-ferrum-overlay', '1');
      host.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;margin:0;padding:0;border:0;background:transparent;';
      const shadow = host.attachShadow({ mode: 'closed' });
      shadow.__host = host;
      const st = document.createElement('style');
      st.textContent = `
        :host { all: initial; }
        .f-link {
          position: fixed;
          left: 8px;
          bottom: 8px;
          max-width: min(520px, 68vw);
          padding: 4px 10px;
          border-radius: 7px;
          background: rgba(11, 11, 15, 0.92);
          border: 1px solid rgba(255, 255, 255, 0.12);
          box-shadow: 0 6px 20px rgba(0, 0, 0, 0.55);
          color: rgba(255, 255, 255, 0.86);
          font: 450 11.5px/1.3 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable", system-ui, sans-serif;
          white-space: nowrap;
          overflow: hidden;
          text-overflow: ellipsis;
          opacity: 0;
          transform: translateY(3px);
          transition: opacity 110ms ease, transform 110ms ease;
          pointer-events: none;
          -webkit-font-smoothing: antialiased;
        }
        .f-link.show { opacity: 1; transform: translateY(0); }
        .f-link.insecure { border-color: rgba(255, 159, 10, 0.45); color: #ffd180; }
        .f-toast {
          position: fixed;
          right: 16px;
          bottom: 16px;
          max-width: min(360px, 76vw);
          padding: 8px 14px;
          border-radius: 10px;
          background: rgba(20, 20, 26, 0.95);
          border: 1px solid rgba(255, 255, 255, 0.16);
          box-shadow: 0 10px 30px rgba(0, 0, 0, 0.65), inset 0 1px 0 rgba(255, 255, 255, 0.08);
          color: #ffffff;
          font: 500 12px/1.35 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable", system-ui, sans-serif;
          letter-spacing: -0.01em;
          opacity: 0;
          transform: translateY(8px);
          transition: opacity 160ms ease, transform 160ms ease;
          pointer-events: none;
          -webkit-font-smoothing: antialiased;
        }
        .f-toast.show { opacity: 1; transform: translateY(0); }
      `;
      linkBar = document.createElement('div');
      linkBar.className = 'f-link';
      linkText = document.createElement('span');
      linkBar.appendChild(linkText);
      toastBox = document.createElement('div');
      toastBox.className = 'f-toast';
      shadow.append(st, linkBar, toastBox);
      document.documentElement.appendChild(host);
      uiShadow = shadow;
      return true;
    }

    function hideLinkPreview() {
      clearTimeout(linkShowTimer);
      if (linkBar) linkBar.classList.remove('show');
    }

    function showLinkPreviewFor(el) {
      const a = el && el.closest ? el.closest('a[href]') : null;
      if (!a) { hideLinkPreview(); return; }
      const rawHref = a.getAttribute('href') || '';
      if (!rawHref || rawHref.startsWith('#') || rawHref.toLowerCase().startsWith('javascript:')) {
        hideLinkPreview();
        return;
      }
      let href = a.href || rawHref;
      if (href.length > 160) href = href.slice(0, 159) + '…';
      clearTimeout(linkShowTimer);
      linkShowTimer = setTimeout(() => {
        if (!ensureOverlayHost()) return;
        linkText.textContent = href;
        linkBar.classList.toggle('insecure', href.startsWith('http://'));
        linkBar.classList.add('show');
      }, 90);
    }

    document.addEventListener('mouseover', (e) => showLinkPreviewFor(e.target), { passive: true, capture: true });
    document.addEventListener('mouseout', (e) => {
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (a && (!e.relatedTarget || !a.contains(e.relatedTarget))) hideLinkPreview();
    }, { passive: true, capture: true });
    document.addEventListener('focusin', (e) => showLinkPreviewFor(e.target), { passive: true, capture: true });
    document.addEventListener('focusout', hideLinkPreview, { passive: true, capture: true });
    document.addEventListener('mousedown', hideLinkPreview, { passive: true, capture: true });
    window.addEventListener('scroll', hideLinkPreview, { passive: true });
    window.addEventListener('blur', hideLinkPreview, { passive: true });

    window.__ferrumShowToast = function(msg) {
      if (!msg || !ensureOverlayHost()) return;
      toastBox.textContent = String(msg);
      toastBox.classList.add('show');
      clearTimeout(toastHideTimer);
      toastHideTimer = setTimeout(() => toastBox.classList.remove('show'), 2600);
    };
  }

  // --- 11. MODO TWITCH DISCRETO (Mini-screen + Auto-Mute + Display Banner Cleanup) ---
  // Strictly gated to *.twitch.tv top-frame so non-Twitch websites incur ZERO overhead.
  // React-safe: NEVER appends nodes or mutates className inside Twitch's React player tree.
  const IS_TWITCH = window.top === window && /(^|\.)twitch\.tv$/i.test(location.hostname);
  if (IS_TWITCH) {
    const TWITCH_DISCREET_CSS = `
      /* Hide standalone Twitch display/sidebar banners without touching the stream or chat */
      [data-a-target="ad-banner"],
      .stream-display-ad__wrapper,
      .stream-display-ad,
      .tw-ad-banner,
      [data-test-selector="stream-display-ad"],
      [data-test-selector="display-ad-slot"],
      .display-ad-slot {
        display: none !important;
        visibility: hidden !important;
        height: 0 !important;
        min-height: 0 !important;
        overflow: hidden !important;
        pointer-events: none !important;
      }

      /* Discreet corner mini-screen via React-safe data attribute directly on <video> */
      video[data-ferrum-tw-ad="1"] {
        position: absolute !important;
        width: 232px !important;
        height: 130px !important;
        right: 16px !important;
        bottom: 56px !important;
        left: auto !important;
        top: auto !important;
        border-radius: 12px !important;
        object-fit: cover !important;
        opacity: 0.45 !important;
        filter: saturate(0.45) brightness(0.84) !important;
        border: 1px solid rgba(255, 255, 255, 0.16) !important;
        box-shadow: 0 12px 32px rgba(0, 0, 0, 0.78) !important;
        z-index: 35 !important;
        transition: opacity 180ms ease, filter 180ms ease !important;
      }
      video[data-ferrum-tw-ad="1"]:hover {
        opacity: 0.9 !important;
        filter: none !important;
      }
    `;

    // Strictly target official Twitch video ad break badges/countdowns ONLY (zero false positives on live streams)
    const STRICT_AD_SELECTORS = '[data-a-target="video-ad-label"], [data-a-target="video-ad-countdown"]';

    let twTimer = null;
    let inAd = false;
    let hitCount = 0;
    let missCount = 0;
    let activeContainer = null;
    let activeVideo = null;
    let savedMuted = false;
    let savedVolume = 1;
    let userExpandedThisBreak = false;
    let userUnmutedThisBreak = false;

    // Isolated closed Shadow DOM host on documentElement for the floating Obsidian status pill
    let twHost = null;
    let twShadow = null;
    let twPill = null;
    let twCdEl = null;
    let twMuteBtn = null;

    function ensureTwPill() {
      if (twPill && twHost && twHost.isConnected) return true;
      if (!document.documentElement) return false;
      twHost = document.createElement('div');
      twHost.id = '__ferrum_tw_discreet_host';
      twHost.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483640;';
      twShadow = twHost.attachShadow({ mode: 'closed' });
      const st = document.createElement('style');
      st.textContent = `
        .pill {
          position: fixed;
          transform: translate(-50%, -50%);
          display: none;
          flex-direction: column;
          align-items: center;
          gap: 8px;
          max-width: 330px;
          padding: 16px 20px;
          border-radius: 16px;
          background: rgba(14, 14, 20, 0.92);
          border: 1px solid rgba(255, 255, 255, 0.12);
          box-shadow: 0 18px 44px rgba(0, 0, 0, 0.68), inset 0 1px 0 rgba(255, 255, 255, 0.06);
          color: rgba(255, 255, 255, 0.92);
          text-align: center;
          backdrop-filter: blur(16px);
          pointer-events: auto;
          font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable", system-ui, sans-serif;
          user-select: none;
        }
        .pill.show { display: flex; }
        .badge {
          display: inline-flex; align-items: center; gap: 6px;
          font-size: 11px; font-weight: 600; letter-spacing: 0.02em;
          color: #d8b4fe; background: rgba(168, 85, 247, 0.16);
          border: 1px solid rgba(168, 85, 247, 0.28);
          border-radius: 999px; padding: 3px 10px;
        }
        .dot {
          width: 6px; height: 6px; border-radius: 50%;
          background: #bf5af2; box-shadow: 0 0 8px rgba(191, 90, 242, 0.8);
        }
        .title { font-size: 13.5px; font-weight: 600; color: #fff; }
        .sub { font-size: 11.5px; color: rgba(255, 255, 255, 0.58); line-height: 1.4; }
        .actions { display: flex; gap: 7px; margin-top: 2px; }
        .btn {
          height: 27px; padding: 0 11px; border-radius: 8px;
          border: 1px solid rgba(255, 255, 255, 0.12);
          background: rgba(255, 255, 255, 0.08);
          color: rgba(255, 255, 255, 0.9);
          font-family: inherit; font-size: 11.5px; font-weight: 550;
          cursor: pointer; transition: background 120ms ease;
        }
        .btn:hover { background: rgba(255, 255, 255, 0.16); }
      `;
      twPill = document.createElement('div');
      twPill.className = 'pill';
      const badge = document.createElement('span');
      badge.className = 'badge';
      const dot = document.createElement('span');
      dot.className = 'dot';
      badge.append(dot, document.createTextNode('Modo Twitch Discreto'));
      const ttl = document.createElement('div');
      ttl.className = 'title';
      ttl.textContent = 'Anuncio reducido y silenciado';
      twCdEl = document.createElement('div');
      twCdEl.className = 'sub';
      const actions = document.createElement('div');
      actions.className = 'actions';
      twMuteBtn = document.createElement('button');
      twMuteBtn.type = 'button';
      twMuteBtn.className = 'btn';
      twMuteBtn.textContent = 'Activar sonido';
      const expandBtn = document.createElement('button');
      expandBtn.type = 'button';
      expandBtn.className = 'btn';
      expandBtn.textContent = 'Ver normal';
      actions.append(twMuteBtn, expandBtn);
      twPill.append(badge, ttl, twCdEl, actions);

      twShadow.appendChild(st);
      twShadow.appendChild(twPill);
      document.documentElement.appendChild(twHost);

      if (twMuteBtn) {
        twMuteBtn.onclick = (e) => {
          e.stopPropagation();
          userUnmutedThisBreak = !userUnmutedThisBreak;
          if (activeVideo && activeVideo.isConnected) {
            try { activeVideo.muted = !userUnmutedThisBreak; } catch (_) {}
          }
          twMuteBtn.textContent = userUnmutedThisBreak ? 'Silenciar' : 'Activar sonido';
        };
      }
      if (expandBtn) {
        expandBtn.onclick = (e) => {
          e.stopPropagation();
          userExpandedThisBreak = true;
          if (activeVideo) activeVideo.removeAttribute('data-ferrum-tw-ad');
          hideTwPill();
        };
      }
      return true;
    }

    function hideTwPill() {
      if (twPill) twPill.classList.remove('show');
    }

    function positionAndShowPill(container, infoText) {
      if (!ensureTwPill()) return;
      const r = container.getBoundingClientRect();
      if (r.width < 320 || r.height < 180 || r.bottom < 40 || r.top > window.innerHeight - 40) {
        hideTwPill();
        return;
      }
      twPill.style.left = Math.round(r.left + r.width / 2) + 'px';
      twPill.style.top = Math.round(r.top + Math.max(80, (r.height - 46) / 2)) + 'px';
      if (twCdEl) {
        twCdEl.textContent = infoText
          ? `${infoText} · El stream volverá automáticamente.`
          : 'Anuncio en esquina inferior derecha · volverá automáticamente.';
      }
      if (twMuteBtn) {
        twMuteBtn.textContent = userUnmutedThisBreak ? 'Silenciar' : 'Activar sonido';
      }
      twPill.classList.add('show');
    }

    function isActiveAdMarker(el) {
      if (!el || !el.isConnected) return false;
      if (el.closest('.chat-room, [data-a-target="right-column-chat-bar"]')) return false;
      const txt = (el.textContent || '').trim();
      if (!txt) return false;
      const st = getComputedStyle(el);
      // Do NOT reject opacity:0 — Twitch fades overlay controls when mouse moves away during a real ad
      if (st.display === 'none' || st.visibility === 'hidden') return false;
      // Reject elements whose ancestor has display:none (width/height === 0)
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    }

    function detectTwitchAd() {
      const nodes = document.querySelectorAll(STRICT_AD_SELECTORS);
      for (const el of nodes) {
        if (!isActiveAdMarker(el)) continue;
        const container = el.closest(
          '[data-test-selector="video-player__video-container"], .video-player__container, [data-a-target="video-player"], .video-player'
        );
        if (!container) continue;
        const vid = container.querySelector('video');
        if (!vid || vid.readyState < 1) continue;
        const rect = container.getBoundingClientRect();
        if (rect.width < 320 || rect.height < 180) continue;
        const lbl = container.querySelector('[data-a-target="video-ad-label"]');
        const cd = container.querySelector('[data-a-target="video-ad-countdown"]');
        const rawText = [lbl?.textContent?.trim(), cd?.textContent?.trim()]
          .filter(Boolean)
          .join(' · ');
        return { container, video: vid, infoText: rawText };
      }
      return null;
    }

    function exitAdMode() {
      document.querySelectorAll('video[data-ferrum-tw-ad]').forEach(v => v.removeAttribute('data-ferrum-tw-ad'));
      hideTwPill();
      if (activeVideo && activeVideo.isConnected) {
        try {
          activeVideo.muted = savedMuted;
          if (typeof savedVolume === 'number' && savedVolume >= 0 && savedVolume <= 1) {
            activeVideo.volume = savedVolume;
          }
        } catch (_) {}
      }
      inAd = false;
      hitCount = 0;
      missCount = 0;
      activeContainer = null;
      activeVideo = null;
      userExpandedThisBreak = false;
      userUnmutedThisBreak = false;
    }

    function tickTwitchDiscreet() {
      if (window.__ferrumTwitchDiscreetDisabled) return;
      if (inAd && activeVideo && !activeVideo.isConnected) {
        exitAdMode();
      }
      if (document.visibilityState !== 'visible') return;

      const found = detectTwitchAd();
      if (found) {
        missCount = 0;
        if (!inAd) {
          hitCount += 1;
          // Require 2 consecutive ticks (~700ms) so transient mounts never cause a flash
          if (hitCount < 2) return;
          inAd = true;
          activeContainer = found.container;
          activeVideo = found.video;
          savedMuted = !!found.video.muted;
          savedVolume = typeof found.video.volume === 'number' ? found.video.volume : 1;
          userExpandedThisBreak = false;
          userUnmutedThisBreak = false;
        } else {
          if (activeVideo && activeVideo !== found.video) {
            activeVideo.removeAttribute('data-ferrum-tw-ad');
          }
          activeContainer = found.container;
          activeVideo = found.video;
        }
        if (!userUnmutedThisBreak && !found.video.muted) {
          try { found.video.muted = true; } catch (_) {}
        }
        if (!userExpandedThisBreak && document.pictureInPictureElement !== found.video) {
          if (found.video.getAttribute('data-ferrum-tw-ad') !== '1') {
            found.video.setAttribute('data-ferrum-tw-ad', '1');
          }
          positionAndShowPill(found.container, found.infoText);
        }
      } else {
        hitCount = 0;
        if (inAd) {
          missCount += 1;
          // 3 consecutive misses (~1.05s) prevents flicker between back-to-back ads
          if (missCount >= 3) {
            exitAdMode();
          }
        }
      }
    }

    window.__ferrumSetTwitchDiscreet = function(enabled) {
      window.__ferrumTwitchDiscreetDisabled = !enabled;
      applyStyle('__ferrum_tw_discreet_style', TWITCH_DISCREET_CSS, !!enabled);
      if (!enabled) {
        if (twTimer) { clearInterval(twTimer); twTimer = null; }
        exitAdMode();
        if (twHost) { twHost.remove(); twHost = null; twShadow = null; twPill = null; }
        return;
      }
      if (!twTimer) {
        twTimer = setInterval(tickTwitchDiscreet, 350);
      }
      tickTwitchDiscreet();
    };
  } else {
    window.__ferrumSetTwitchDiscreet = function() {};
  }

  const boot = () => {
    if (!window.__ferrumCosmeticDisabled) applyStyle('__ferrum_cosmetic_style', COSMETIC_CSS, true);
    if (!window.__ferrumCookieBlockDisabled) applyStyle('__ferrum_cookie_style', COOKIE_BANNER_CSS, true);
    if (IS_TWITCH && !window.__ferrumTwitchDiscreetDisabled) {
      window.__ferrumSetTwitchDiscreet(true);
    }
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot, { once: true });
  } else {
    boot();
  }
})();
"#;

const URL_SUBSTRING_RULES: &[(&str, BlockCategory, bool)] = &[
    ("/pagead/", BlockCategory::Ad, false),
    ("/adservice/", BlockCategory::Ad, false),
    ("/ads/ad", BlockCategory::Ad, true),
    ("/adserver/", BlockCategory::Ad, true),
    ("/adclick", BlockCategory::Ad, true),
    ("/doubleclick/", BlockCategory::Ad, false),
    ("/prebid", BlockCategory::Ad, true),
    ("/gpt/pubads", BlockCategory::Ad, false),
    ("show_ads.js", BlockCategory::Ad, false),
    ("adsbygoogle.js", BlockCategory::Ad, false),
    ("/api/stats/ads", BlockCategory::Ad, false),
    ("/pagead/interaction", BlockCategory::Ad, false),
    ("/g/collect?", BlockCategory::Analytics, false),
    ("/j/collect?", BlockCategory::Analytics, true),
    ("/r/collect?", BlockCategory::Analytics, true),
    ("/analytics.js", BlockCategory::Analytics, true),
    ("/gtag/js", BlockCategory::Analytics, true),
    ("/gtm.js", BlockCategory::Tracker, true),
    ("/fbevents.js", BlockCategory::Social, true),
    ("/tr/?id=", BlockCategory::Social, true),
    ("/pixel.gif", BlockCategory::Tracker, true),
    ("/pixel.png", BlockCategory::Tracker, true),
    ("/telemetry/", BlockCategory::Tracker, true),
    ("/beacon?", BlockCategory::Tracker, true),
    ("/track/event", BlockCategory::Tracker, true),
    ("/sponsored_content", BlockCategory::Ad, true),
    ("coinhive.min.js", BlockCategory::Security, false),
    ("cryptonight.wasm", BlockCategory::Security, false),
];

const SECURITY_MALWARE_DOMAINS: &[&str] = &[
    "coinhive.com",
    "coin-hive.com",
    "authedmine.com",
    "cryptoloot.pro",
    "crypto-loot.com",
    "jsecoin.com",
    "minero.cc",
    "webminepool.com",
    "ppoi.org",
    "monerominer.rocks",
    "papoto.com",
    "afminer.com",
    "coinimp.com",
    "browsermine.com",
    "miner.pr0gramm.com",
    "deepminer.org",
    "hashing.win",
    "webmine.cz",
    "minemytraffic.com",
    "2giga.link",
    "ad-maven.com",
    "admaven.com",
    "clickadu.com",
    "hilltopads.net",
    "pushame.com",
    "pushwhy.com",
    "onclickalgo.com",
    "onclkds.com",
    "deloplen.com",
    "dolohen.com",
    "pushub.net",
    "pushnami.com",
    "notifpush.com",
    "propu.sh",
    "gloyah.net",
    "o333o.com",
    "jshosting.bid",
    "minr.pw",
    "coinnebula.com",
    "reasedoper.pw",
    "mataharirama.xyz",
    "pussl48.com",
    "trafredirect.com",
    "adskeeper.co.uk",
];

const AD_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "tpc.googlesyndication.com",
    "fundingchoicesmessages.google.com",
    "ads.google.com",
    "adclick.g.doubleclick.net",
    "pubads.g.doubleclick.net",
    "securepubads.g.doubleclick.net",
    "cm.g.doubleclick.net",
    "stats.g.doubleclick.net",
    "amazon-adsystem.com",
    "aax.amazon-adsystem.com",
    "c.amazon-adsystem.com",
    "fls-na.amazon-adsystem.com",
    "adnxs.com",
    "ib.adnxs.com",
    "acdn.adnxs.com",
    "criteo.com",
    "criteo.net",
    "static.criteo.net",
    "bidder.criteo.com",
    "taboola.com",
    "cdn.taboola.com",
    "trc.taboola.com",
    "outbrain.com",
    "widgets.outbrain.com",
    "log.outbrainimg.com",
    "pubmatic.com",
    "ads.pubmatic.com",
    "hbopenbid.pubmatic.com",
    "rubiconproject.com",
    "fastlane.rubiconproject.com",
    "pixel.rubiconproject.com",
    "openx.net",
    "rtb.openx.net",
    "us-u.openx.net",
    "casalemedia.com",
    "as-sec.casalemedia.com",
    "indexww.com",
    "js-sec.indexww.com",
    "smartadserver.com",
    "diff.smartadserver.com",
    "adform.net",
    "track.adform.net",
    "serving-sys.com",
    "bs.serving-sys.com",
    "advertising.com",
    "adtech.de",
    "adtechus.com",
    "adsrvr.org",
    "match.adsrvr.org",
    "insight.adsrvr.org",
    "media.net",
    "contextual.media.net",
    "bidswitch.net",
    "x.bidswitch.net",
    "triplelift.com",
    "tlx.3lift.com",
    "3lift.com",
    "sharethrough.com",
    "btlr.sharethrough.com",
    "sovrn.com",
    "ap.lijit.com",
    "lijit.com",
    "teads.tv",
    "a.teads.tv",
    "t.teads.tv",
    "yieldmo.com",
    "ads.yieldmo.com",
    "gumgum.com",
    "g2.gumgum.com",
    "revcontent.com",
    "trends.revcontent.com",
    "mgid.com",
    "servicer.mgid.com",
    "popads.net",
    "c1.popads.net",
    "popcash.net",
    "propellerads.com",
    "propellerclick.com",
    "exoclick.com",
    "syndication.exoclick.com",
    "juicyads.com",
    "trafficjunky.net",
    "adsterra.com",
    "highcpmgate.com",
    "unityads.unity3d.com",
    "applovin.com",
    "vungle.com",
    "inmobi.com",
    "mopub.com",
    "flurry.com",
    "moatads.com",
    "z.moatads.com",
    "doubleverify.com",
    "cdn.doubleverify.com",
    "adsafeprotected.com",
    "pixel.adsafeprotected.com",
    "fwmrm.net",
    "innovid.com",
    "spotxchange.com",
    "springserve.com",
    "connatix.com",
    "kargo.com",
    "adroll.com",
    "d.adroll.com",
    "s.adroll.com",
    "zemanta.com",
    "b1sync.zemanta.com",
    "medianet.com",
    "adblade.com",
    "buysellads.com",
    "srv.buysellads.com",
    "carbonads.com",
    "srv.carbonads.net",
    "ethicalads.io",
    "ads.yahoo.com",
    "adserver.yahoo.com",
    "gemini.yahoo.com",
    "ads.linkedin.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "ads.pinterest.com",
    "ads.tiktok.com",
    "ads.reddit.com",
    "alb.reddit.com",
    "events.redditmedia.com",
    "bat.bing.com",
    "c.bing.com",
    "ads.microsoft.com",
    "adnxs-simple.com",
    "richaudience.com",
    "seedtag.com",
    "aniview.com",
    "vidazoo.com",
    "primis.tech",
    "minute.ly",
    "anyclip.com",
    "exelator.com",
    "bluekai.com",
    "tags.bluekai.com",
    "krxd.net",
    "cdn.krxd.net",
    "demdex.net",
    "dpm.demdex.net",
    "omtrdc.net",
    "everesttech.net",
    "rlcdn.com",
    "idsync.rlcdn.com",
    "tapad.com",
    "pixel.tapad.com",
    "crwdcntrl.net",
    "bcp.crwdcntrl.net",
    "eyeota.net",
    "agkn.com",
    "liadm.com",
    "idx.liadm.com",
    "id5-sync.com",
    "intentiq.com",
    "audigent.com",
    "narrative.io",
    "permutive.com",
    "zeotap.com",
];

const TRACKER_DOMAINS: &[&str] = &[
    "googletagmanager.com",
    "scorecardresearch.com",
    "sb.scorecardresearch.com",
    "quantserve.com",
    "pixel.quantserve.com",
    "quantcount.com",
    "hotjar.com",
    "static.hotjar.com",
    "script.hotjar.com",
    "vars.hotjar.com",
    "fullstory.com",
    "edge.fullstory.com",
    "rs.fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "script.crazyegg.com",
    "luckyorange.com",
    "clarity.ms",
    "www.clarity.ms",
    "c.clarity.ms",
    "logrocket.io",
    "cdn.logrocket.io",
    "smartlook.com",
    "rec.smartlook.com",
    "contentsquare.net",
    "t.contentsquare.net",
    "quantummetric.com",
    "browser-intake-datadoghq.com",
    "rum.browser-intake-datadoghq.com",
    "js-agent.newrelic.com",
    "bam.nr-data.net",
    "bam-cell.nr-data.net",
    "bugsnag.com",
    "notify.bugsnag.com",
    "rollbar.com",
    "api2.branch.io",
    "appsflyer.com",
    "adjust.com",
    "kochava.com",
    "singular.net",
    "braze.com",
    "sdk.iad-01.braze.com",
    "onesignal.com",
    "cdn.onesignal.com",
    "clevertap.com",
    "moengage.com",
    "webengage.com",
    "js.hs-analytics.net",
    "js.hs-scripts.com",
    "js.hs-banner.com",
    "track.hubspot.com",
    "mktoresp.com",
    "munchkin.marketo.net",
    "pardot.com",
    "pi.pardot.com",
    "bizible.com",
    "cdn.bizible.com",
    "6sc.co",
    "j.6sc.co",
    "clearbit.com",
    "x.clearbitjs.com",
    "api-iam.intercom.io",
    "optimizely.com",
    "logx.optimizely.com",
    "vwo.com",
    "dev.visualwebsiteoptimizer.com",
    "abtasty.com",
    "kameleoon.eu",
    "cookielaw.org",
    "cdn.cookielaw.org",
    "onetrust.com",
    "trustarc.com",
    "consent.trustarc.com",
    "quantcast.mgr.consensu.org",
    "privacy-mgmt.com",
    "didomi.io",
    "sdk.privacy-center.org",
    "consent.cookiebot.com",
    "app.usercentrics.eu",
    "bounceexchange.com",
    "tag.bounceexchange.com",
    "wknd.ai",
    "tag.wknd.ai",
    "skimresources.com",
    "s.skimresources.com",
    "viglink.com",
    "cdn.viglink.com",
    "narrativ.com",
    "bam-x.com",
    "collector.github.com",
    "events.data.microsoft.com",
    "vortex.data.microsoft.com",
    "telemetry.mozilla.org",
];

const ANALYTICS_DOMAINS: &[&str] = &[
    "google-analytics.com",
    "ssl.google-analytics.com",
    "www.google-analytics.com",
    "region1.google-analytics.com",
    "analytics.google.com",
    "stats.wp.com",
    "pixel.wp.com",
    "mixpanel.com",
    "api.mixpanel.com",
    "api-js.mixpanel.com",
    "cdn.mxpnl.com",
    "segment.io",
    "segment.com",
    "api.segment.io",
    "cdn.segment.com",
    "amplitude.com",
    "api.amplitude.com",
    "api2.amplitude.com",
    "cdn.amplitude.com",
    "heapanalytics.com",
    "cdn.heapanalytics.com",
    "pendo.io",
    "cdn.pendo.io",
    "data.pendo.io",
    "posthog.com",
    "us.i.posthog.com",
    "eu.i.posthog.com",
    "plausible.io",
    "matomo.cloud",
    "chartbeat.com",
    "chartbeat.net",
    "static.chartbeat.com",
    "ping.chartbeat.net",
    "parsely.com",
    "cdn.parsely.com",
    "p1.parsely.com",
    "kissmetrics.com",
    "i.kissmetrics.io",
    "woopra.com",
    "static.woopra.com",
    "clicky.com",
    "static.getclicky.com",
    "statcounter.com",
    "c.statcounter.com",
    "histats.com",
    "s10.histats.com",
    "mc.yandex.ru",
    "mc.yandex.com",
    "hm.baidu.com",
    "cnzz.com",
    "umeng.com",
    "tiqcdn.com",
    "tags.tiqcdn.com",
    "ensighten.com",
    "nexus.ensighten.com",
    "adobedtm.com",
    "assets.adobedtm.com",
    "2o7.net",
    "sc.omtrdc.net",
    "snowplowanalytics.com",
    "rudderstack.com",
    "rudderlabs.com",
    "collector.app.rudderstack.com",
    "mparticle.com",
    "jssdks.mparticle.com",
    "tealiumiq.com",
    "collect.tealiumiq.com",
];

const SOCIAL_TRACKER_DOMAINS: &[&str] = &[
    "connect.facebook.net",
    "pixel.facebook.com",
    "an.facebook.com",
    "analytics.tiktok.com",
    "business-api.tiktok.com",
    "snap.licdn.com",
    "px.ads.linkedin.com",
    "ct.pinterest.com",
    "tr.snapchat.com",
    "sc-static.net",
    "analytics.twitter.com",
    "platform.twitter.com",
    "syndication.twitter.com",
    "pixel.reddit.com",
    "addthis.com",
    "s7.addthis.com",
    "sharethis.com",
    "platform-api.sharethis.com",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ads_trackers_cryptominers_and_adblock_rules() {
        let dir = std::env::temp_dir().join("ferrum_ab_empty_test");
        let mut engine = AdBlockEngine::new(&BrowserSettings::default(), &dir);
        assert!(engine.is_block_popups());
        assert!(engine.is_twitch_discreet());

        assert_eq!(
            engine
                .check_request(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    Some("example.com"),
                    "script",
                    false
                )
                .map(|d| d.category),
            Some(BlockCategory::Ad)
        );
        assert_eq!(
            engine
                .check_request(
                    "https://coinhive.com/lib/coinhive.min.js",
                    Some("example.com"),
                    "script",
                    false
                )
                .map(|d| d.category),
            Some(BlockCategory::Security)
        );

        // Verify Brave adblock-rust engine integration + serialization round-trip
        let mut fs_set = FilterSet::new(false);
        fs_set.add_filter_list(
            "||custom-ad-network.test^$third-party".to_string(),
            ParseOptions::default(),
        );
        let brave = BraveAdblockEngine::new_with_filter_set(fs_set);
        let bytes = brave.serialize();
        let mut restored = BraveAdblockEngine::default();
        restored.deserialize(&bytes).unwrap();
        engine.install_brave_engine(restored, 1);

        assert_eq!(
            engine
                .check_request(
                    "https://cdn.custom-ad-network.test/banner.js",
                    Some("news.org"),
                    "script",
                    false
                )
                .map(|d| d.category),
            Some(BlockCategory::EasyList)
        );

        // Verify historical privacy analytics recording + top domains + daily rollup
        engine.record_blocked(
            1,
            "https://pagead2.googlesyndication.com/ad.js",
            &BlockDecision {
                domain: "pagead2.googlesyndication.com".into(),
                category: BlockCategory::Ad,
            },
        );
        engine.record_blocked(
            1,
            "https://www.google-analytics.com/g/collect",
            &BlockDecision {
                domain: "www.google-analytics.com".into(),
                category: BlockCategory::Analytics,
            },
        );
        let snap = engine.analytics_snapshot();
        assert_eq!(snap.daily.len(), 7);
        assert_eq!(snap.daily.last().unwrap().blocked, 2);
        assert_eq!(snap.top_domains.len(), 2);
        assert_eq!(snap.categories.len(), 2);

        // Regression tests for modern web compatibility (X / Twitter, Tailwind CSS v4, OAuth, direct navigations)
        assert!(
            !PAGE_SHIELD_AND_TOOLS_INIT_SCRIPT.contains(r#"[class*="cookie-banner""#),
            "Wildcard cookie-banner CSS selector breaks Tailwind apps like x.com"
        );
        assert!(
            !PAGE_SHIELD_AND_TOOLS_INIT_SCRIPT.contains(".sp-message-open"),
            ".sp-message-open is placed on <html>/<body> by Sourcepoint and hides entire pages"
        );
        assert!(
            engine
                .check_request("https://t.co/abc123", Some("x.com"), "document", true)
                .is_none(),
            "t.co outbound links from x.com must never be blocked"
        );
        assert!(
            engine
                .check_request(
                    "https://platform.twitter.com/widgets.js",
                    Some("x.com"),
                    "script",
                    false
                )
                .is_none(),
            "Sibling twitter.com assets on x.com must be treated as first-party"
        );
        assert!(
            engine
                .check_request("https://posthog.com/", Some("google.com"), "document", true)
                .is_none(),
            "Top-level navigation to tracker/analytics company sites must not return blank 204"
        );
    }
}
