(function () {
  const CONCEPT_INFO = {
    space: {
      title: "Space & Context",
      en: "A bounded world (codebase, spec corpus, incident, curriculum) partitioned into local contexts with explicit vocabularies and rules.",
      ja: "コードベース・仕様書群・障害・カリキュラムなどの分析対象空間。局所的な語彙やルールが適用される Context を持ちます。",
    },
    logic: {
      title: "Sheaf / SAT / Logic",
      en: "Checks local-to-global consistency across contexts using cellular sheaves, Dung argumentation, SAT+MUS, EL_bot ontology, and deontic rules.",
      ja: "層（Sheaf）・Dung 議論フレームワーク・SAT+MUS・EL⊥ 記述論理・義務論理などで局所と大域の整合性を厳密に検査します。",
    },
    obstruction: {
      title: "Obstruction",
      en: "A structured, witness-bearing reason why gluing, constraints, or invariants fail — such as a minimal unsatisfiable core or negative cycle.",
      ja: "貼り合わせ失敗・制約違反・循環などを根拠証跡（MUS・負閉路・正当化公理）つきで表現する構造化オブジェクトです。",
    },
    candidate: {
      title: "CompletionCandidate",
      en: "Plausible repair or missing structure (e.g. MCS relaxation or AI proposal). Always emitted with ReviewStatus::Unreviewed until approved.",
      ja: "MCS 修復案や AI の推論などの補完候補。人間のレビューで承認されるまで常に ReviewStatus::Unreviewed に隔離されます。",
    },
    projection: {
      title: "Projection",
      en: "Purpose-specific views for humans, AI agents, audits, or CLIs — with declared information loss rather than flattening the core model.",
      ja: "人間向けレポート・AI エージェント・監査・CLI へ情報損失を明示したうえで投影する出力ビューです。",
    },
  };

  let currentLang = "en";

  function applyLang(lang) {
    currentLang = lang === "ja" ? "ja" : "en";
    document.documentElement.lang = currentLang;
    document.querySelectorAll("[data-en][data-ja]").forEach((el) => {
      el.textContent = el.dataset[currentLang];
    });
    document.querySelectorAll(".lang-btn").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.lang === currentLang);
    });
    const activeNode = document.querySelector(".hg-node.active");
    if (activeNode) {
      updateInspector(activeNode.dataset.concept);
    }
    try {
      window.localStorage.setItem("hg-site-lang", currentLang);
    } catch (_) {
      // ignore storage errors
    }
  }

  function updateInspector(key) {
    const info = CONCEPT_INFO[key];
    if (!info) return;
    const titleEl = document.getElementById("inspector-title");
    const descEl = document.getElementById("inspector-desc");
    if (titleEl) titleEl.textContent = info.title;
    if (descEl) descEl.textContent = info[currentLang];
  }

  // Language switcher
  document.querySelectorAll(".lang-btn").forEach((btn) => {
    btn.addEventListener("click", () => applyLang(btn.dataset.lang));
  });

  // Hero SVG interactive nodes
  const nodes = document.querySelectorAll(".hg-node");
  nodes.forEach((node) => {
    const select = () => {
      nodes.forEach((n) => n.classList.remove("active"));
      node.classList.add("active");
      updateInspector(node.dataset.concept);
    };
    node.addEventListener("click", select);
    node.addEventListener("mouseenter", select);
  });

  // Primitive category filter
  const filterButtons = document.querySelectorAll(".filter-btn");
  const primCards = document.querySelectorAll(".prim-card");
  filterButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      const cat = btn.dataset.filter;
      filterButtons.forEach((b) => b.classList.toggle("active", b === btn));
      primCards.forEach((card) => {
        const show = cat === "all" || card.dataset.category === cat;
        card.classList.toggle("hidden", !show);
      });
    });
  });

  // Quickstart code tabs
  const tabButtons = document.querySelectorAll(".tab-btn");
  const codePanels = document.querySelectorAll(".code-panel");
  tabButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.tab;
      tabButtons.forEach((b) => b.classList.toggle("active", b === btn));
      codePanels.forEach((p) => p.classList.toggle("active", p.id === target));
    });
  });

  // Copy button
  const copyBtn = document.getElementById("copy-code-btn");
  if (copyBtn) {
    copyBtn.addEventListener("click", () => {
      const active = document.querySelector(".code-panel.active");
      if (!active || !navigator.clipboard) return;
      navigator.clipboard.writeText(active.innerText).then(() => {
        const prev = copyBtn.textContent;
        copyBtn.textContent = currentLang === "ja" ? "コピー済み" : "Copied!";
        setTimeout(() => {
          copyBtn.textContent = prev;
        }, 1500);
      });
    });
  }

  // Initial language preference
  let saved = null;
  try {
    saved = window.localStorage.getItem("hg-site-lang");
  } catch (_) {
    saved = null;
  }
  const initial =
    saved === "ja" || saved === "en"
      ? saved
      : (navigator.language || "").toLowerCase().startsWith("ja")
        ? "ja"
        : "en";
  applyLang(initial);
})();
