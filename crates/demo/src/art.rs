//! Illustrations for the demo's rich emails, drawn as SVG so they're
//! original and brand-free.  Sent as inline (`cid:`) images, like real mail.

/// Sunset over the sea and hills (travel newsletter hero).
pub fn coast() -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="260" viewBox="0 0 600 260">
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#f6c39b"/><stop offset="0.55" stop-color="#f3a98a"/><stop offset="1" stop-color="#c98fa8"/>
    </linearGradient>
    <linearGradient id="sea" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#6f8fb3"/><stop offset="1" stop-color="#3d5a80"/>
    </linearGradient>
  </defs>
  <rect width="600" height="260" fill="url(#sky)"/>
  <circle cx="410" cy="150" r="46" fill="#fde7c4"/>
  <path d="M0 160 L90 110 L170 150 L250 95 L340 155 L430 120 L520 160 L600 130 L600 190 L0 190 Z" fill="#a3728d"/>
  <path d="M0 175 L120 140 L210 172 L300 135 L400 178 L500 150 L600 176 L600 200 L0 200 Z" fill="#7d5b7e"/>
  <rect y="185" width="600" height="75" fill="url(#sea)"/>
  <g stroke="#fde7c4" stroke-width="3" stroke-linecap="round" opacity="0.7">
    <line x1="370" y1="200" x2="450" y2="200"/><line x1="385" y1="214" x2="435" y2="214"/><line x1="398" y1="228" x2="422" y2="228"/>
  </g>
  <g stroke="#e9eef5" stroke-width="2" stroke-linecap="round" opacity="0.5">
    <line x1="60" y1="215" x2="110" y2="215"/><line x1="160" y1="240" x2="230" y2="240"/><line x1="500" y1="236" x2="560" y2="236"/>
  </g>
</svg>"##.into()
}

/// Pine forest (travel card).
pub fn forest() -> String {
    let trees: String = (0..9)
        .map(|i| {
            let x = 10 + i * 32;
            let h = 70 + (i * 37 % 40);
            let fill = ["#2f5d50", "#3e7363", "#24493f"][i as usize % 3];
            format!(r##"<path d="M{x} 150 L{} {} L{} 150 Z" fill="{fill}"/>"##, x + 18, 150 - h, x + 36)
        })
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150" viewBox="0 0 300 150">
  <rect width="300" height="150" fill="#dfe9e1"/>
  <circle cx="240" cy="40" r="18" fill="#f5e6b8"/>
  {trees}
</svg>"##
    )
}

/// A lake with a small boat (travel card).
pub fn lake() -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150" viewBox="0 0 300 150">
  <rect width="300" height="150" fill="#e7eef6"/>
  <path d="M0 80 L60 45 L120 75 L190 35 L260 72 L300 55 L300 90 L0 90 Z" fill="#9db4cc"/>
  <rect y="88" width="300" height="62" fill="#5f86ad"/>
  <path d="M120 112 L180 112 L170 124 L130 124 Z" fill="#f4efe6"/>
  <line x1="150" y1="112" x2="150" y2="92" stroke="#f4efe6" stroke-width="2"/>
  <path d="M150 94 L166 108 L150 108 Z" fill="#f2b28c"/>
</svg>"##.into()
}

/// A book cover (order confirmation).
pub fn book() -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="200" viewBox="0 0 140 200">
  <rect width="140" height="200" rx="4" fill="#3d5a80"/>
  <rect x="0" width="10" height="200" fill="#2e4766"/>
  <g fill="#e9eef5">
    <ellipse cx="60" cy="70" rx="30" ry="14"/><ellipse cx="82" cy="62" rx="22" ry="16"/><ellipse cx="96" cy="72" rx="20" ry="11"/>
    <ellipse cx="45" cy="118" rx="18" ry="8" opacity="0.7"/><ellipse cx="60" cy="113" rx="14" ry="10" opacity="0.7"/>
  </g>
  <text x="70" y="160" text-anchor="middle" font-family="Georgia, serif" font-size="13" fill="#fde7c4">A Field Guide</text>
  <text x="70" y="177" text-anchor="middle" font-family="Georgia, serif" font-size="13" fill="#fde7c4">to Clouds</text>
</svg>"##.into()
}

/// The harbour at night (photo club).
pub fn harbour() -> String {
    let stars: String = [(40, 30), (90, 60), (150, 20), (220, 45), (300, 25), (360, 70), (430, 35), (520, 55), (570, 20), (260, 80)]
        .iter()
        .map(|(x, y)| format!(r##"<circle cx="{x}" cy="{y}" r="1.6" fill="#fdf6e3"/>"##))
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="280" viewBox="0 0 600 280">
  <defs>
    <linearGradient id="night" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#0f1a33"/><stop offset="1" stop-color="#2c3e66"/>
    </linearGradient>
  </defs>
  <rect width="600" height="280" fill="url(#night)"/>
  {stars}
  <circle cx="480" cy="70" r="26" fill="#f5ecd0"/>
  <circle cx="491" cy="62" r="24" fill="#16223f"/>
  <rect y="190" width="600" height="90" fill="#13203b"/>
  <g fill="#1d2b4a"><rect x="40" y="140" width="60" height="50"/><rect x="110" y="120" width="40" height="70"/><rect x="160" y="150" width="80" height="40"/></g>
  <g fill="#f2c46d"><rect x="50" y="150" width="8" height="8"/><rect x="72" y="165" width="8" height="8"/><rect x="120" y="135" width="6" height="6"/><rect x="135" y="160" width="6" height="6"/><rect x="180" y="160" width="8" height="8"/></g>
  <rect x="250" y="182" width="230" height="8" fill="#2a3a5e"/>
  <g stroke="#2a3a5e" stroke-width="5"><line x1="270" y1="190" x2="270" y2="215"/><line x1="330" y1="190" x2="330" y2="215"/><line x1="390" y1="190" x2="390" y2="215"/><line x1="450" y1="190" x2="450" y2="215"/></g>
  <g stroke="#f2c46d" stroke-width="2" opacity="0.6"><line x1="52" y1="205" x2="64" y2="205"/><line x1="118" y1="215" x2="128" y2="215"/><line x1="178" y1="225" x2="192" y2="225"/></g>
  <g stroke="#f5ecd0" stroke-width="2" opacity="0.5"><line x1="460" y1="210" x2="500" y2="210"/><line x1="468" y1="224" x2="492" y2="224"/></g>
</svg>"##
    )
}

/// Abstract grid composition (design newsletter hero).
pub fn grid() -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="560" height="200" viewBox="0 0 560 200">
  <rect width="560" height="200" fill="#f4efe6"/>
  <g stroke="#d9cfbf" stroke-width="1">
    <line x1="80" y1="0" x2="80" y2="200"/><line x1="160" y1="0" x2="160" y2="200"/><line x1="240" y1="0" x2="240" y2="200"/>
    <line x1="320" y1="0" x2="320" y2="200"/><line x1="400" y1="0" x2="400" y2="200"/><line x1="480" y1="0" x2="480" y2="200"/>
    <line x1="0" y1="50" x2="560" y2="50"/><line x1="0" y1="100" x2="560" y2="100"/><line x1="0" y1="150" x2="560" y2="150"/>
  </g>
  <rect x="80" y="50" width="160" height="100" fill="#2f5d50"/>
  <rect x="240" y="100" width="80" height="50" fill="#e0a458"/>
  <circle cx="400" cy="75" r="45" fill="#c96f4a"/>
  <rect x="440" y="120" width="80" height="60" fill="#3d5a80" transform="rotate(-8 480 150)"/>
  <rect x="20" y="160" width="140" height="10" fill="#1f2a2a"/>
</svg>"##.into()
}

/// A tea tin label concept (three colourways).
pub fn tin(body: &str, label: &str, leaf: &str, name: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="190" viewBox="0 0 150 190">
  <rect width="150" height="190" fill="#f7f4ee"/>
  <rect x="35" y="22" width="80" height="16" rx="3" fill="#8a8f96"/>
  <rect x="30" y="36" width="90" height="135" rx="6" fill="{body}"/>
  <rect x="30" y="70" width="90" height="62" fill="{label}"/>
  <path d="M75 82 C92 86 96 104 75 122 C54 104 58 86 75 82 Z" fill="{leaf}"/>
  <line x1="75" y1="88" x2="75" y2="118" stroke="{label}" stroke-width="1.5"/>
  <text x="75" y="156" text-anchor="middle" font-family="Georgia, serif" font-size="11" fill="{label}">{name}</text>
</svg>"##
    )
}

/// Monthly bar chart (studio report).
pub fn chart() -> String {
    let values = [42, 55, 48, 63, 58, 71];
    let months = ["Jun", "Jul", "Aug", "Sep", "Oct", "Nov"];
    let bars: String = values
        .iter()
        .zip(months)
        .enumerate()
        .map(|(i, (v, m))| {
            let x = 50 + i * 75;
            let h = v * 2;
            let fill = if i == values.len() - 1 { "#2f5d50" } else { "#a9c4b8" };
            format!(
                r##"<rect x="{x}" y="{}" width="44" height="{h}" rx="3" fill="{fill}"/><text x="{}" y="196" text-anchor="middle" font-family="sans-serif" font-size="11" fill="#6b6f73">{m}</text><text x="{}" y="{}" text-anchor="middle" font-family="sans-serif" font-size="11" fill="#33373b">{v}</text>"##,
                180 - h,
                x + 22,
                x + 22,
                174 - h
            )
        })
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="520" height="210" viewBox="0 0 520 210">
  <rect width="520" height="210" fill="#ffffff"/>
  <g stroke="#e6e8ea"><line x1="40" y1="40" x2="510" y2="40"/><line x1="40" y1="80" x2="510" y2="80"/><line x1="40" y1="120" x2="510" y2="120"/><line x1="40" y1="180" x2="510" y2="180" stroke="#c9cdd1"/></g>
  {bars}
</svg>"##
    )
}

#[cfg(test)]
mod dump {
    /// `DEMO_ART_DIR=/some/dir cargo test -p tokushi-demo dump_art` writes the SVGs for a look.
    #[test]
    fn dump_art() {
        let Some(dir) = std::env::var_os("DEMO_ART_DIR") else { return };
        let dir = std::path::Path::new(&dir);
        let art = [
            ("coast", super::coast()), ("forest", super::forest()), ("lake", super::lake()), ("book", super::book()),
            ("harbour", super::harbour()), ("grid", super::grid()), ("chart", super::chart()),
            ("tin-b", super::tin("#2f5d50", "#f4efe6", "#3e7363", "EVERGREEN")),
        ];
        for (name, svg) in art {
            std::fs::write(dir.join(format!("{name}.svg")), svg).unwrap();
        }
    }
}
