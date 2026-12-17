import Prism from 'prismjs';
import 'prismjs/components/prism-c.js';
import 'prismjs/components/prism-bash.js';
import 'prismjs/themes/prism-tomorrow.css';
import { updateVersionFromGithub } from './github.js';

function initMobileMenu() {
  const menuBtn = document.querySelector('.mobile-menu-btn');
  const navLinks = document.querySelector('.nav-links');
  if (!menuBtn || !navLinks) return;

  menuBtn.addEventListener('click', () => {
    const isOpen = navLinks.classList.toggle('open');
    menuBtn.setAttribute('aria-expanded', String(isOpen));
  });

  navLinks.querySelectorAll('a').forEach((link) => {
    link.addEventListener('click', () => {
      navLinks.classList.remove('open');
      menuBtn.setAttribute('aria-expanded', 'false');
    });
  });
}

function showCopiedState(button) {
  const original = button.dataset.label || button.textContent;
  button.dataset.label = original;
  button.textContent = 'Copied!';
  button.classList.add('copied');
  window.setTimeout(() => {
    button.textContent = original;
    button.classList.remove('copied');
  }, 1800);
}

function copyText(text, button) {
  if (!navigator.clipboard || !text) return;
  navigator.clipboard.writeText(text).then(() => showCopiedState(button));
}

function initCodeShowcase() {
  const tabs = document.querySelectorAll('.code-tabs .tab');
  const contents = document.querySelectorAll('.code-body .code-content');
  const showcaseCopyBtn = document.getElementById('showcaseCopyBtn');

  tabs.forEach((tab) => {
    tab.addEventListener('click', () => {
      const targetId = tab.getAttribute('data-target');

      tabs.forEach((t) => {
        t.classList.remove('active');
        t.setAttribute('aria-selected', 'false');
      });
      contents.forEach((c) => c.classList.remove('active'));

      tab.classList.add('active');
      tab.setAttribute('aria-selected', 'true');

      const targetEl = targetId ? document.getElementById(targetId) : null;
      if (targetEl) targetEl.classList.add('active');
    });
  });

  if (showcaseCopyBtn) {
    showcaseCopyBtn.addEventListener('click', () => {
      const activeCode = document.querySelector('.code-content.active code');
      if (activeCode) {
        copyText(activeCode.innerText, showcaseCopyBtn);
      }
    });
  }

  document.querySelectorAll('[data-copy]').forEach((btn) => {
    btn.addEventListener('click', () => {
      copyText(btn.getAttribute('data-copy') || '', btn);
    });
  });
}

function initRevealAnimations() {
  const elements = document.querySelectorAll('.reveal');
  if (!elements.length) return;

  if (!('IntersectionObserver' in window)) {
    elements.forEach((el) => el.classList.add('is-visible'));
    return;
  }

  const observer = new IntersectionObserver(
    (entries) => {
      entries.forEach((entry) => {
        if (entry.isIntersecting) {
          entry.target.classList.add('is-visible');
          observer.unobserve(entry.target);
        }
      });
    },
    { threshold: 0.12 }
  );

  elements.forEach((el) => observer.observe(el));
}

document.addEventListener('DOMContentLoaded', () => {
  updateVersionFromGithub('bytebunkers/viyal');
  Prism.highlightAll();
  initMobileMenu();
  initCodeShowcase();
  initRevealAnimations();
});
