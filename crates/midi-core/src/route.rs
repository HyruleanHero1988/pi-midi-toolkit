//! USB MIDI port routing matrix (pure; no device I/O).
//!
//! A route maps one or more source port needles to one or more destination
//! port needles. Empty `sources` means "all hardware inputs" (Auto/ALL).
//! Legacy single-pair presets keep using [`crate::PortsConfig`];
//! [`crate::EnginePreset::effective_routes`] synthesizes one route from it.

use serde::{Deserialize, Serialize};

use crate::ports::is_virtual_port_name;
use crate::preset::PortsConfig;

/// Soft cap for kiosk / engine route tables.
pub const MAX_ROUTES: usize = 8;

/// One USB MIDI route: source port(s) → destination port(s).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteConfig {
    /// Optional UI label.
    #[serde(default)]
    pub name: String,
    /// Disabled routes are skipped and should flush stuck notes when toggled off.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Port-name substrings. Empty = all non-virtual hardware inputs.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Port-name substrings. At least one required when the route is enabled.
    #[serde(default)]
    pub destinations: Vec<String>,
}

fn default_enabled() -> bool {
    true
}

impl RouteConfig {
    /// Build a 1:1 route from legacy port filters.
    pub fn from_ports(ports: &PortsConfig) -> Self {
        Self {
            name: String::new(),
            enabled: true,
            sources: if ports.input.trim().is_empty() {
                Vec::new()
            } else {
                vec![ports.input.clone()]
            },
            destinations: if ports.output.trim().is_empty() {
                Vec::new()
            } else {
                vec![ports.output.clone()]
            },
        }
    }

    /// True when this route's sources accept `input_port_name`.
    pub fn matches_input(&self, input_port_name: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if is_virtual_port_name(input_port_name) {
            return false;
        }
        if self.sources.is_empty() {
            return true;
        }
        let hay = input_port_name.to_ascii_lowercase();
        self.sources.iter().any(|needle| {
            let n = needle.trim();
            !n.is_empty() && hay.contains(&n.to_ascii_lowercase())
        })
    }

    /// Destination needles for this route (trimmed, non-empty).
    pub fn destination_needles(&self) -> impl Iterator<Item = &str> + '_ {
        self.destinations
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }
}

/// Resolve destination port-name needles for one live input across a route table.
///
/// Returns needles in route order (may contain duplicates when several routes
/// share an output — callers send once per unique opened port).
pub fn destination_needles_for_input<'a>(
    routes: &'a [RouteConfig],
    input_port_name: &str,
) -> Vec<&'a str> {
    let mut out = Vec::new();
    for route in routes {
        if !route.matches_input(input_port_name) {
            continue;
        }
        for dest in route.destination_needles() {
            out.push(dest);
        }
    }
    out
}

/// Expand destination needles against a live output port list.
///
/// Each needle picks every matching non-virtual name (substring). Empty needle
/// lists yield nothing — callers should not open Auto outs here; the kiosk
/// fills concrete OUT filters before writing the live preset.
pub fn resolve_destination_ports(
    destination_needles: &[&str],
    available_outputs: &[String],
) -> Vec<String> {
    let mut resolved = Vec::new();
    for needle in destination_needles {
        let needle_lc = needle.trim().to_ascii_lowercase();
        if needle_lc.is_empty() {
            continue;
        }
        for name in available_outputs {
            if is_virtual_port_name(name) {
                continue;
            }
            if name.to_ascii_lowercase().contains(&needle_lc)
                && !resolved.iter().any(|existing: &String| existing == name)
            {
                resolved.push(name.clone());
            }
        }
    }
    resolved
}

/// Inputs that should be opened for a route table.
///
/// Empty sources on an enabled route → every non-virtual name in `available_inputs`.
pub fn resolve_source_ports(routes: &[RouteConfig], available_inputs: &[String]) -> Vec<String> {
    let mut opened = Vec::new();
    let mut open_all = false;
    for route in routes {
        if !route.enabled {
            continue;
        }
        if route.sources.iter().all(|s| s.trim().is_empty()) {
            open_all = true;
            continue;
        }
        for needle in &route.sources {
            let needle_lc = needle.trim().to_ascii_lowercase();
            if needle_lc.is_empty() {
                continue;
            }
            for name in available_inputs {
                if is_virtual_port_name(name) {
                    continue;
                }
                if name.to_ascii_lowercase().contains(&needle_lc)
                    && !opened.iter().any(|existing: &String| existing == name)
                {
                    opened.push(name.clone());
                }
            }
        }
    }
    if open_all {
        for name in available_inputs {
            if is_virtual_port_name(name) {
                continue;
            }
            if !opened.iter().any(|existing: &String| existing == name) {
                opened.push(name.clone());
            }
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(sources: &[&str], destinations: &[&str]) -> RouteConfig {
        RouteConfig {
            name: String::new(),
            enabled: true,
            sources: sources.iter().map(|s| (*s).to_string()).collect(),
            destinations: destinations.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn one_to_one_independent_routes() {
        let routes = vec![
            route(&["ControllerA"], &["OutX"]),
            route(&["ControllerB"], &["OutY"]),
        ];
        assert_eq!(
            destination_needles_for_input(&routes, "USB ControllerA MIDI 1"),
            vec!["OutX"]
        );
        assert_eq!(
            destination_needles_for_input(&routes, "USB ControllerB MIDI 1"),
            vec!["OutY"]
        );
        assert!(destination_needles_for_input(&routes, "Other Keyboard").is_empty());
    }

    #[test]
    fn one_to_many_fanout() {
        let routes = vec![route(&["MPK"], &["U2MIDI", "MOTU"])];
        assert_eq!(
            destination_needles_for_input(&routes, "MPK mini 3"),
            vec!["U2MIDI", "MOTU"]
        );
        let outs = vec![
            "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
            "MOTU M2:MOTU M2 MIDI 1 24:0".into(),
            "Midi Through:Midi Through Port-0 14:0".into(),
        ];
        let resolved = resolve_destination_ports(&["U2MIDI", "MOTU"], &outs);
        assert_eq!(resolved.len(), 2);
        assert!(resolved[0].contains("U2MIDI"));
        assert!(resolved[1].contains("MOTU"));
    }

    #[test]
    fn many_to_one_merge_skips_unselected() {
        let routes = vec![route(&["MPK", "Keystep"], &["U2MIDI"])];
        assert_eq!(
            destination_needles_for_input(&routes, "Akai MPK mini"),
            vec!["U2MIDI"]
        );
        assert_eq!(
            destination_needles_for_input(&routes, "Arturia Keystep 37"),
            vec!["U2MIDI"]
        );
        assert!(destination_needles_for_input(&routes, "Launchkey Mini").is_empty());
    }

    #[test]
    fn empty_sources_match_all_hardware() {
        let routes = vec![route(&[], &["U2MIDI"])];
        assert_eq!(
            destination_needles_for_input(&routes, "Any USB Keyboard"),
            vec!["U2MIDI"]
        );
        assert!(destination_needles_for_input(&routes, "Midi Through Port-0").is_empty());
    }

    #[test]
    fn disabled_route_is_skipped() {
        let mut routes = vec![route(&["MPK"], &["U2MIDI"])];
        routes[0].enabled = false;
        assert!(destination_needles_for_input(&routes, "MPK mini").is_empty());
    }

    #[test]
    fn resolve_sources_opens_union() {
        let routes = vec![
            route(&["MPK"], &["OutA"]),
            route(&["Keystep"], &["OutB"]),
        ];
        let available = vec![
            "Akai MPK mini".into(),
            "Arturia Keystep".into(),
            "Other".into(),
            "Midi Through".into(),
        ];
        let opened = resolve_source_ports(&routes, &available);
        assert_eq!(opened, vec!["Akai MPK mini", "Arturia Keystep"]);
    }

    #[test]
    fn from_ports_legacy() {
        let r = RouteConfig::from_ports(&PortsConfig {
            input: "USB".into(),
            output: "U2MIDI".into(),
        });
        assert_eq!(r.sources, vec!["USB"]);
        assert_eq!(r.destinations, vec!["U2MIDI"]);
        let auto = RouteConfig::from_ports(&PortsConfig {
            input: String::new(),
            output: "U2MIDI".into(),
        });
        assert!(auto.sources.is_empty());
        assert!(auto.matches_input("Any Keyboard"));
    }
}
