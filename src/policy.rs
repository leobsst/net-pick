//! Décision de routage : fonctions pures, sans accès au système.
//!
//! Une politique est une suite de niveaux. Le premier niveau qui contient une
//! interface disponible est « actif » ; les suivants ne servent que si la
//! connexion échoue. Quand le kill switch est actif, la suite s'arrête avant
//! les interfaces que l'utilisateur n'a pas choisies.

use crate::{
    apps::App,
    model::{ANY_VPN, AppRule, Config, IfaceKey, Kind, Spread},
    netif::Iface,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Exit {
    pub key: IfaceKey,
    pub index: u32,
    /// Appartient au niveau actif (faux pour un secours).
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Use(Vec<Exit>),
    /// Aucune interface autorisée n'est disponible, ou application bloquée.
    Block,
    /// L'interface active ne gère pas cette famille d'adresses. On refuse au
    /// lieu de passer ailleurs : l'application réessaie en IPv4 et rien ne fuit.
    Refuse,
}

pub struct Net<'a> {
    pub config: &'a Config,
    pub ifaces: &'a [Iface],
    pub system_default: Option<&'a str>,
}

impl<'a> Net<'a> {
    pub fn rule_for(&self, app: Option<&App>) -> Option<(&'a str, &'a AppRule)> {
        let rules = &self.config.rules;
        app?.ids().find_map(|id| rules.get_key_value(id).filter(|(_, r)| !r.is_default()).map(|(k, r)| (k.as_str(), r)))
    }

    /// Connexion dont le processus est introuvable. Elle vient peut-être d'une
    /// application protégée : dès qu'il en existe une, mieux vaut refuser.
    pub fn allows_unidentified(&self) -> bool {
        !self.config.rules.values().any(|r| r.kill_switch || r.blocked)
    }

    fn resolve(&self, key: &str) -> Option<&'a Iface> {
        self.ifaces
            .iter()
            .filter(|i| i.online)
            .find(|i| if key == ANY_VPN { i.kind == Kind::Vpn } else { i.key == key })
    }

    fn default_tiers(&self) -> Vec<Vec<&'a Iface>> {
        let config = self.config;
        let main = config.default_iface.as_deref().or(self.system_default);
        let mut tiers = vec![
            main.and_then(|k| self.resolve(k)).into_iter().collect(),
            config.default_fallback.as_deref().and_then(|k| self.resolve(k)).into_iter().collect(),
        ];
        if !config.default_kill_switch {
            let mut rest: Vec<_> = self.ifaces.iter().filter(|i| i.online).collect();
            rest.sort_by_key(|i| i.kind);
            tiers.push(rest);
        }
        tiers
    }

    /// `seed` choisit l'interface de départ quand il y en a plusieurs.
    pub fn decide(&self, app: Option<&App>, v6: bool, seed: impl FnOnce(Spread) -> usize) -> Verdict {
        let mut spread = Spread::Priority;
        let tiers = match self.rule_for(app) {
            Some((_, rule)) if rule.blocked => return Verdict::Block,
            Some((_, rule)) => {
                spread = rule.spread;
                let mut tiers = vec![
                    rule.interfaces.iter().filter_map(|k| self.resolve(k)).collect(),
                    rule.fallback.as_deref().and_then(|k| self.resolve(k)).into_iter().collect(),
                ];
                if !rule.kill_switch {
                    tiers.extend(self.default_tiers());
                }
                tiers
            }
            None => self.default_tiers(),
        };

        let mut tiers = tiers.into_iter().skip_while(|t: &Vec<&Iface>| t.is_empty());
        let Some(active) = tiers.next() else { return Verdict::Block };
        let mut active: Vec<_> = active.into_iter().filter(|i| i.supports(v6)).collect();
        if active.is_empty() {
            return Verdict::Refuse;
        }
        let shift = seed(spread) % active.len();
        active.rotate_left(shift);

        let mut exits: Vec<Exit> = Vec::new();
        let ranked =
            active.into_iter().map(|i| (i, true)).chain(tiers.flatten().filter(|i| i.supports(v6)).map(|i| (i, false)));
        for (iface, primary) in ranked {
            if exits.iter().all(|e| e.index != iface.index) {
                exits.push(Exit { key: iface.key.clone(), index: iface.index, primary });
            }
        }
        Verdict::Use(exits)
    }

    /// Une connexion ouverte reste-t-elle conforme après un changement ?
    /// `degraded` : établie sur un secours car le niveau actif ne répondait pas.
    pub fn still_valid(&self, app: Option<&App>, v6: bool, index: u32, degraded: bool) -> bool {
        match self.decide(app, v6, |_| 0) {
            Verdict::Use(exits) => exits.iter().any(|e| e.index == index && (e.primary || degraded)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(key: &str, index: u32, kind: Kind) -> Iface {
        Iface {
            key: key.into(),
            index,
            label: key.into(),
            kind,
            online: true,
            ipv4: vec!["10.0.0.2".parse().unwrap()],
            ipv6: vec![],
            v6_internet: false,
            rx_bytes: 0,
            tx_bytes: 0,
        }
    }

    fn app() -> App {
        App { id: "/A.app".into(), name: "A".into(), exe: "/A.app/bin/a".into() }
    }

    fn config(rule: AppRule) -> Config {
        Config { rules: [("/A.app".to_string(), rule)].into(), ..Default::default() }
    }

    fn keys(config: &Config, ifaces: &[Iface], v6: bool, seed: usize) -> Result<Vec<String>, Verdict> {
        let net = Net { config, ifaces, system_default: Some("wifi") };
        match net.decide(Some(&app()), v6, |_| seed) {
            Verdict::Use(exits) => Ok(exits.into_iter().map(|e| e.key).collect()),
            other => Err(other),
        }
    }

    #[test]
    fn kill_switch_never_reaches_an_unchosen_interface() {
        let mut vpn = iface("vpn", 3, Kind::Vpn);
        let config = config(AppRule {
            interfaces: vec!["vpn".into()],
            fallback: Some("usb".into()),
            kill_switch: true,
            ..Default::default()
        });
        let wifi = iface("wifi", 1, Kind::Wifi);
        let usb = iface("usb", 2, Kind::UsbTether);

        let all = [wifi.clone(), usb.clone(), vpn.clone()];
        assert_eq!(keys(&config, &all, false, 0).unwrap(), ["vpn", "usb"]);
        vpn.online = false;
        let down = [wifi.clone(), usb, vpn.clone()];
        assert_eq!(keys(&config, &down, false, 0).unwrap(), ["usb"]);
        assert_eq!(keys(&config, &[wifi, vpn], false, 0), Err(Verdict::Block));
    }

    #[test]
    fn without_kill_switch_the_default_interface_takes_over() {
        let config = config(AppRule { interfaces: vec!["vpn".into()], ..Default::default() });
        let ifaces = [iface("eth", 1, Kind::Ethernet), iface("wifi", 2, Kind::Wifi)];
        assert_eq!(keys(&config, &ifaces, false, 0).unwrap(), ["wifi", "eth"]);
    }

    #[test]
    fn ipv6_is_refused_rather_than_leaked_outside_an_ipv4_only_vpn() {
        let config = config(AppRule { interfaces: vec![ANY_VPN.into()], ..Default::default() });
        let mut wifi = iface("wifi", 1, Kind::Wifi);
        wifi.v6_internet = true;
        let ifaces = [wifi, iface("utun7", 9, Kind::Vpn)];
        assert_eq!(keys(&config, &ifaces, true, 0), Err(Verdict::Refuse));
    }

    #[test]
    fn several_interfaces_are_rotated_by_the_seed() {
        let config =
            config(AppRule { interfaces: vec!["wifi".into(), "usb".into()], kill_switch: true, ..Default::default() });
        let ifaces = [iface("wifi", 1, Kind::Wifi), iface("usb", 2, Kind::UsbTether)];
        assert_eq!(keys(&config, &ifaces, false, 0).unwrap(), ["wifi", "usb"]);
        assert_eq!(keys(&config, &ifaces, false, 1).unwrap(), ["usb", "wifi"]);
    }

    #[test]
    fn flow_on_a_fallback_is_cut_when_the_primary_returns() {
        let config =
            config(AppRule { interfaces: vec!["vpn".into()], fallback: Some("wifi".into()), ..Default::default() });
        let ifaces = [iface("wifi", 1, Kind::Wifi), iface("vpn", 3, Kind::Vpn)];
        let net = Net { config: &config, ifaces: &ifaces, system_default: Some("wifi") };
        assert!(!net.still_valid(Some(&app()), false, 1, false));
        assert!(net.still_valid(Some(&app()), false, 1, true));
        assert!(net.still_valid(Some(&app()), false, 3, false));
    }
}
