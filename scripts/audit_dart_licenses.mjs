#!/usr/bin/env node
/**
 * Zero-dependency Dart/Flutter dependency license auditor for DuskTavern.
 *
 * Strictly enforces AGENTS.md §2 & docs/ARCHITECTURE.md §6.1 using anchored
 * SPDX standard-template matching with POSITIVE allowlists for headings,
 * copyright lines, and holder clauses (no loose keyword/blacklist heuristics).
 *
 * Allowed (auto-pass):
 *   MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC,
 *   Zlib, BSL-1.0, CC0-1.0, Unlicense, Unicode-3.0
 *
 * Restricted / Forbidden (hard-blocked):
 *   MPL-2.0, GPL, AGPL, LGPL, SSPL, BUSL, BSD-4-Clause, MIT-0, JSON,
 *   any license with appended or injected custom terms, or unknown/missing LICENSE.
 *
 * Usage:
 *   node scripts/audit_dart_licenses.mjs \
 *     --pubspec-lock app/pubspec.lock \
 *     --pub-cache ~/.pub-cache
 *
 * Exit codes:
 *   0 = all packages pass the strict allowlist
 *   1 = forbidden/restricted/unknown/modified license or missing metadata
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const ALLOWED_LICENSES = new Set([
  'MIT',
  'Apache-2.0',
  'BSD-2-Clause',
  'BSD-3-Clause',
  'ISC',
  'Zlib',
  'BSL-1.0',
  'CC0-1.0',
  'Unlicense',
  'Unicode-3.0',
]);

const KNOWN_FLUTTER_SDK_PACKAGES = new Set([
  'flutter',
  'flutter_driver',
  'flutter_goldens',
  'flutter_localizations',
  'flutter_test',
  'flutter_web_plugins',
  'integration_test',
  'sky_engine',
]);

// Official SPDX Apache-2.0 normalized body (through "END OF TERMS AND CONDITIONS").
const APACHE_2_0_BODY = "apache license version 2.0, january 2004 http://www.apache.org/licenses/ terms and conditions for use, reproduction, and distribution 1. definitions. \"license\" shall mean the terms and conditions for use, reproduction, and distribution as defined by sections 1 through 9 of this document. \"licensor\" shall mean the copyright owner or entity authorized by the copyright owner that is granting the license. \"legal entity\" shall mean the union of the acting entity and all other entities that control, are controlled by, or are under common control with that entity. for the purposes of this definition, \"control\" means (i) the power, direct or indirect, to cause the direction or management of such entity, whether by contract or otherwise, or (ii) ownership of fifty percent (50%) or more of the outstanding shares, or (iii) beneficial ownership of such entity. \"you\" (or \"your\") shall mean an individual or legal entity exercising permissions granted by this license. \"source\" form shall mean the preferred form for making modifications, including but not limited to software source code, documentation source, and configuration files. \"object\" form shall mean any form resulting from mechanical transformation or translation of a source form, including but not limited to compiled object code, generated documentation, and conversions to other media types. \"work\" shall mean the work of authorship, whether in source or object form, made available under the license, as indicated by a copyright notice that is included in or attached to the work (an example is provided in the appendix below). \"derivative works\" shall mean any work, whether in source or object form, that is based on (or derived from) the work and for which the editorial revisions, annotations, elaborations, or other modifications represent, as a whole, an original work of authorship. for the purposes of this license, derivative works shall not include works that remain separable from, or merely link (or bind by name) to the interfaces of, the work and derivative works thereof. \"contribution\" shall mean any work of authorship, including the original version of the work and any modifications or additions to that work or derivative works thereof, that is intentionally submitted to licensor for inclusion in the work by the copyright owner or by an individual or legal entity authorized to submit on behalf of the copyright owner. for the purposes of this definition, \"submitted\" means any form of electronic, verbal, or written communication sent to the licensor or its representatives, including but not limited to communication on electronic mailing lists, source code control systems, and issue tracking systems that are managed by, or on behalf of, the licensor for the purpose of discussing and improving the work, but excluding communication that is conspicuously marked or otherwise designated in writing by the copyright owner as \"not a contribution.\" \"contributor\" shall mean licensor and any individual or legal entity on behalf of whom a contribution has been received by licensor and subsequently incorporated within the work. 2. grant of copyright license. subject to the terms and conditions of this license, each contributor hereby grants to you a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable copyright license to reproduce, prepare derivative works of, publicly display, publicly perform, sublicense, and distribute the work and such derivative works in source or object form. 3. grant of patent license. subject to the terms and conditions of this license, each contributor hereby grants to you a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable (except as stated in this section) patent license to make, have made, use, offer to sell, sell, import, and otherwise transfer the work, where such license applies only to those patent claims licensable by such contributor that are necessarily infringed by their contribution(s) alone or by combination of their contribution(s) with the work to which such contribution(s) was submitted. if you institute patent litigation against any entity (including a cross-claim or counterclaim in a lawsuit) alleging that the work or a contribution incorporated within the work constitutes direct or contributory patent infringement, then any patent licenses granted to you under this license for that work shall terminate as of the date such litigation is filed. 4. redistribution. you may reproduce and distribute copies of the work or derivative works thereof in any medium, with or without modifications, and in source or object form, provided that you meet the following conditions: (a) you must give any other recipients of the work or derivative works a copy of this license; and (b) you must cause any modified files to carry prominent notices stating that you changed the files; and (c) you must retain, in the source form of any derivative works that you distribute, all copyright, patent, trademark, and attribution notices from the source form of the work, excluding those notices that do not pertain to any part of the derivative works; and (d) if the work includes a \"notice\" text file as part of its distribution, then any derivative works that you distribute must include a readable copy of the attribution notices contained within such notice file, excluding those notices that do not pertain to any part of the derivative works, in at least one of the following places: within a notice text file distributed as part of the derivative works; within the source form or documentation, if provided along with the derivative works; or, within a display generated by the derivative works, if and wherever such third-party notices normally appear. the contents of the notice file are for informational purposes only and do not modify the license. you may add your own attribution notices within derivative works that you distribute, alongside or as an addendum to the notice text from the work, provided that such additional attribution notices cannot be construed as modifying the license. you may add your own copyright statement to your modifications and may provide additional or different license terms and conditions for use, reproduction, or distribution of your modifications, or for any such derivative works as a whole, provided your use, reproduction, and distribution of the work otherwise complies with the conditions stated in this license. 5. submission of contributions. unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you to the licensor shall be under the terms and conditions of this license, without any additional terms or conditions. notwithstanding the above, nothing herein shall supersede or modify the terms of any separate license agreement you may have executed with licensor regarding such contributions. 6. trademarks. this license does not grant permission to use the trade names, trademarks, service marks, or product names of the licensor, except as required for reasonable and customary use in describing the origin of the work and reproducing the content of the notice file. 7. disclaimer of warranty. unless required by applicable law or agreed to in writing, licensor provides the work (and each contributor provides its contributions) on an \"as is\" basis, without warranties or conditions of any kind, either express or implied, including, without limitation, any warranties or conditions of title, non-infringement, merchantability, or fitness for a particular purpose. you are solely responsible for determining the appropriateness of using or redistributing the work and assume any risks associated with your exercise of permissions under this license. 8. limitation of liability. in no event and under no legal theory, whether in tort (including negligence), contract, or otherwise, unless required by applicable law (such as deliberate and grossly negligent acts) or agreed to in writing, shall any contributor be liable to you for damages, including any direct, indirect, special, incidental, or consequential damages of any character arising as a result of this license or out of the use or inability to use the work (including but not limited to damages for loss of goodwill, work stoppage, computer failure or malfunction, or any and all other commercial damages or losses), even if such contributor has been advised of the possibility of such damages. 9. accepting warranty or additional liability. while redistributing the work or derivative works thereof, you may choose to offer, and charge a fee for, acceptance of support, warranty, indemnity, or other liability obligations and/or rights consistent with this license. however, in accepting such obligations, you may act only on your own behalf and on your sole responsibility, not on behalf of any other contributor, and only if you agree to indemnify, defend, and hold each contributor harmless for any liability incurred by, or claims asserted against, such contributor by reason of your accepting any such warranty or additional liability. end of terms and conditions";

// Official SPDX CC0-1.0 Universal normalized body.
const CC0_1_0_BODY = "creative commons legal code cc0 1.0 universal creative commons corporation is not a law firm and does not provide legal services. distribution of this document does not create an attorney-client relationship. creative commons provides this information on an \"as-is\" basis. creative commons makes no warranties regarding the use of this document or the information or works provided hereunder, and disclaims liability for damages resulting from the use of this document or the information or works provided hereunder. statement of purpose the laws of most jurisdictions throughout the world automatically confer exclusive copyright and related rights (defined below) upon the creator and subsequent owner(s) (each and all, an \"owner\") of an original work of authorship and/or a database (each, a \"work\"). certain owners wish to permanently relinquish those rights to a work for the purpose of contributing to a commons of creative, cultural and scientific works (\"commons\") that the public can reliably and without fear of later claims of infringement build upon, modify, incorporate in other works, reuse and redistribute as freely as possible in any form whatsoever and for any purposes, including without limitation commercial purposes. these owners may contribute to the commons to promote the ideal of a free culture and the further production of creative, cultural and scientific works, or to gain reputation or greater distribution for their work in part through the use and efforts of others. for these and/or other purposes and motivations, and without any expectation of additional consideration or compensation, the person associating cc0 with a work (the \"affirmer\"), to the extent that he or she is an owner of copyright and related rights in the work, voluntarily elects to apply cc0 to the work and publicly distribute the work under its terms, with knowledge of his or her copyright and related rights in the work and the meaning and intended legal effect of cc0 on those rights. 1. copyright and related rights. a work made available under cc0 may be protected by copyright and related or neighboring rights (\"copyright and related rights\"). copyright and related rights include, but are not limited to, the following: i. the right to reproduce, adapt, distribute, perform, display, communicate, and translate a work; ii. moral rights retained by the original author(s) and/or performer(s); iii. publicity and privacy rights pertaining to a person's image or likeness depicted in a work; iv. rights protecting against unfair competition in regards to a work, subject to the limitations in paragraph 4(a), below; v. rights protecting the extraction, dissemination, use and reuse of data in a work; vi. database rights (such as those arising under directive 96/9/ec of the european parliament and of the council of 11 march 1996 on the legal protection of databases, and under any national implementation thereof, including any amended or successor version of such directive); and vii. other similar, equivalent or corresponding rights throughout the world based on applicable law or treaty, and any national implementations thereof. 2. waiver. to the greatest extent permitted by, but not in contravention of, applicable law, affirmer hereby overtly, fully, permanently, irrevocably and unconditionally waives, abandons, and surrenders all of affirmer's copyright and related rights and associated claims and causes of action, whether now known or unknown (including existing as well as future claims and causes of action), in the work (i) in all territories worldwide, (ii) for the maximum duration provided by applicable law or treaty (including future time extensions), (iii) in any current or future medium and for any number of copies, and (iv) for any purpose whatsoever, including without limitation commercial, advertising or promotional purposes (the \"waiver\"). affirmer makes the waiver for the benefit of each member of the public at large and to the detriment of affirmer's heirs and successors, fully intending that such waiver shall not be subject to revocation, rescission, cancellation, termination, or any other legal or equitable action to disrupt the quiet enjoyment of the work by the public as contemplated by affirmer's express statement of purpose. 3. public license fallback. should any part of the waiver for any reason be judged legally invalid or ineffective under applicable law, then the waiver shall be preserved to the maximum extent permitted taking into account affirmer's express statement of purpose. in addition, to the extent the waiver is so judged affirmer hereby grants to each affected person a royalty-free, non transferable, non sublicensable, non exclusive, irrevocable and unconditional license to exercise affirmer's copyright and related rights in the work (i) in all territories worldwide, (ii) for the maximum duration provided by applicable law or treaty (including future time extensions), (iii) in any current or future medium and for any number of copies, and (iv) for any purpose whatsoever, including without limitation commercial, advertising or promotional purposes (the \"license\"). the license shall be deemed effective as of the date cc0 was applied by affirmer to the work. should any part of the license for any reason be judged legally invalid or ineffective under applicable law, such partial invalidity or ineffectiveness shall not invalidate the remainder of the license, and in such case affirmer hereby affirms that he or she will not (i) exercise any of his or her remaining copyright and related rights in the work or (ii) assert any associated claims and causes of action with respect to the work, in either case contrary to affirmer's express statement of purpose. 4. limitations and disclaimers. a. no trademark or patent rights held by affirmer are waived, abandoned, surrendered, licensed or otherwise affected by this document. b. affirmer offers the work as-is and makes no representations or warranties of any kind concerning the work, express, implied, statutory or otherwise, including without limitation warranties of title, merchantability, fitness for a particular purpose, non infringement, or the absence of latent or other defects, accuracy, or the present or absence of errors, whether or not discoverable, all to the greatest extent permissible under applicable law. c. affirmer disclaims responsibility for clearing rights of other persons that may apply to the work or any use thereof, including without limitation any person's copyright and related rights in the work. further, affirmer disclaims responsibility for obtaining any necessary consents, permissions or other rights required for any use of the work. d. affirmer understands and acknowledges that creative commons is not a party to this document and has no duty or obligation with respect to this cc0 or use of the work.";

// Positive closed-set allowlist for known multi-word copyright entities.
const KNOWN_COPYRIGHT_ENTITIES = new Set([
  'the dart project authors',
  'the flutter authors',
  'the chromium authors',
  'the dart authors',
  'the authors',
  'the author',
  'the package authors',
  'the project authors',
  'the copyright holders',
  'the copyright holder',
  'the contributors',
  'the regents of the university of california',
  'google inc',
  'google inc.',
  'google llc',
  'google',
  'google llc and contributors',
  'google inc. and contributors',
  'facebook, inc.',
  'meta platforms, inc.',
  'microsoft corporation',
  'apple inc.',
  'unicode, inc.',
  'dart team',
  'flutter team',
  // Verified MIT author handle for flutter_rust_bridge 2.11.1 (reviewed in PR #4).
  'fzyzcjy',
  // Verified Apache-2.0 author in url_launcher_web 2.4.1 bundled platform_detect.
  'workiva inc',
  'workiva inc.',
  // Verified MIT author for liquid_glass_renderer 0.2.0-dev.4 and motor 1.1.0.
  'tim lehmann for whynotmake.it',
  '<owner>',
  '<copyright holder>',
  '<copyright holders>',
  'copyright holder',
  'copyright holders',
  'all rights reserved',
]);

// Positive closed-set allowlist for standard lowercase connector / org words in entity names.
const ALLOWED_ENTITY_LOWER_WORDS = new Set([
  'of',
  'and',
  'the',
  'de',
  'van',
  'von',
  'la',
  'du',
  'der',
  'bin',
  'al',
  'for',
  '&',
  'inc',
  'inc.',
  'ltd',
  'ltd.',
  'llc',
  'llc.',
  'llp',
  'llp.',
  'corp',
  'corp.',
  'co',
  'co.',
  'plc',
  'gmbh',
  's.a.',
  's.r.l.',
  'p.c.',
  'project',
  'authors',
  'author',
  'contributors',
  'contributor',
  'foundation',
  'team',
  'owner',
  'owners',
  'holders',
  'holder',
  'software',
]);

// Positive closed-set allowlist for MIT liability clause: "IN NO EVENT SHALL <H> BE LIABLE".
const STANDARD_MIT_HOLDERS = new Set([
  'the authors or copyright holders',
  'the author or copyright holders',
  'the authors or the copyright holders',
  'the authors or copyright holder',
  'the authors or other copyright holders',
  'the copyright holders',
  'the copyright holder',
  'the authors',
  'the author',
  'the author or authors',
  'the copyright owner or contributors',
  'the copyright owners or contributors',
  'the copyright holders or contributors',
  'the copyright holder or contributors',
  'copyright holders',
  'the authors and copyright holders',
  'google inc.',
  'google inc',
  'google llc',
  'the dart project authors',
  'the flutter authors',
]);

// Positive closed-set allowlist for BSD-3 endorsement clause: "Neither the name of <H> nor the names of its contributors".
const STANDARD_BSD_ENDORSEMENT_HOLDERS = new Set([
  'the copyright holder',
  'the copyright holders',
  'the copyright owner',
  'the copyright owners',
  'the copyright holder or contributors',
  'the copyright holders or contributors',
  'the organization',
  'the author',
  'the authors',
  'the project',
  'the university',
  'the regents of the university of california',
  'the regents',
  'google inc.',
  'google inc',
  'google llc',
  'google',
  'the dart project authors',
  'the flutter authors',
  'the chromium authors',
  'facebook, inc.',
  'meta platforms, inc.',
  'microsoft corporation',
  'apple inc.',
]);

// Positive closed-set allowlist for BSD-2/BSD-3 AS-IS and liability clauses.
const STANDARD_BSD_LIABILITY_HOLDERS = new Set([
  'the copyright holders and contributors',
  'the copyright holder and contributors',
  'the copyright holder or contributors',
  'the copyright holders or contributors',
  'the copyright owner and contributors',
  'the copyright owner or contributors',
  'the copyright owners and contributors',
  'the copyright owners or contributors',
  'copyright holders and contributors',
  'copyright holder or contributors',
  'copyright holder and contributors',
  'copyright holders or contributors',
  'the copyright holder',
  'the copyright holders',
  'the copyright owner',
  'the copyright owners',
  'copyright holder',
  'copyright owner',
  'the regents and contributors',
  'the contributors',
  'the author and contributors',
  'the author or contributors',
  'the authors and contributors',
  'the authors or contributors',
  'the author',
  'the authors',
  'author',
  'authors',
  'google inc.',
  'google inc',
  'google llc',
  'the dart project authors',
  'the flutter authors',
  'the chromium authors',
]);

function normalizeForMatch(raw) {
  return raw
    .replace(/\r\n/g, '\n')
    .replace(/[\u2018\u2019]/g, "'")
    .replace(/[\u201C\u201D]/g, '"')
    .replace(/[\u2013\u2014]/g, '-')
    .replace(/\u00A0/g, ' ')
    .replace(/\bhttps:\/\//gi, 'http://')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
}

function stripTrailingContact(entity) {
  return entity
    .replace(/\s*<[^<>@\s]+@[^<>@\s]+\.[^<>@\s]+>\s*$/g, '')
    .replace(/\s*\(https?:\/\/[^\s()]+\)\s*$/g, '')
    .replace(/\s*https?:\/\/[^\s()]+$/g, '')
    .trim();
}

/**
 * Positive structural check for a person or organization copyright entity name.
 * Rejects free-form natural-language clauses (even without blacklisted words).
 */
function isStrictEntityName(rawEntity) {
  if (!rawEntity) return false;
  const cleaned = stripTrailingContact(rawEntity)
    .replace(/\.+$/, '')
    .trim();
  if (!cleaned || cleaned.length > 100) return false;

  const lower = cleaned.toLowerCase();
  if (KNOWN_COPYRIGHT_ENTITIES.has(lower)) {
    return true;
  }

  // Strictly disallow clause punctuation anywhere inside an entity name
  if (/[;:!?="]/.test(cleaned)) {
    return false;
  }

  // Allow common legal abbreviations with period, reject mid-string sentence breaks
  const withoutAbbrevs = cleaned.replace(
    /\b(inc|ltd|co|corp|llc|llp|plc|gmbh|s\.a|s\.r\.l|p\.c|st|jr|sr|dr|mr|ms)\./gi,
    '$1',
  );
  if (/\.\s+[A-Za-z0-9]/.test(withoutAbbrevs)) {
    return false;
  }

  // Split into whitespace tokens; limit to at most 5 tokens (handles "Name, Inc." / "First M. Last" / "Org Name Foundation").
  const rawTokens = cleaned.split(/\s+/).filter(Boolean);
  if (rawTokens.length === 0 || rawTokens.length > 5) {
    return false;
  }

  let connectorCount = 0;
  for (const rawTok of rawTokens) {
    const tok = rawTok.replace(/^[,(]+|[,)]+$/g, '');
    if (!tok) continue;
    const tokLower = tok.toLowerCase();

    if (ALLOWED_ENTITY_LOWER_WORDS.has(tokLower)) {
      if (['of', 'and', 'the', 'for', '&'].includes(tokLower)) {
        connectorCount += 1;
      }
      continue;
    }

    // Proper noun (starts with uppercase ASCII letter) or uppercase acronym/handle or single initial ("M.")
    if (/^[A-Z][A-Za-z0-9'.&-]*$/.test(tok) || /^[A-Z0-9&.-]+$/.test(tok)) {
      continue;
    }

    // Any other lowercase word (e.g. "you", "may", "not", "use", "this", "military", "purposes") is REJECTED!
    return false;
  }

  if (connectorCount > 2) {
    return false;
  }

  return true;
}

function normalizeOwnerForBinding(owner) {
  return normalizeForMatch(stripTrailingContact(owner)).replace(/[.,]+$/, '').trim();
}

/**
 * Parses a strictly validated leading copyright notice line.
 * Returns { ok: boolean, owner: string | null }.
 */
function parseStrictCopyrightLine(trimmed) {
  const spdxMatch = trimmed.match(/^spdx-license-identifier:\s*([a-z0-9.+-]+)$/i);
  if (spdxMatch) {
    return { ok: ALLOWED_LICENSES.has(spdxMatch[1]), owner: null };
  }
  if (/^all rights reserved\.?$/i.test(trimmed)) {
    return { ok: true, owner: null };
  }
  if (/^(?:portions\s+)?(?:copyright|\(c\)|©)\b/i.test(trimmed)) {
    let rest = trimmed
      .replace(/^(?:portions\s+)?(?:copyright|\(c\)|©)\s*(?:\(c\)|©)?\s*/i, '')
      .replace(/^by\s+/i, '')
      .replace(/\s*all rights reserved\.?$/i, '')
      .trim();

    // Strip standard year / year-range / placeholder prefix: e.g. "2015-2025, ", "(c) 2020 ", "<year> "
    rest = rest
      .replace(/^(?:<year>|\d{4}(?:\s*[-–,]\s*(?:\d{4}|present))*)\s*,?\s*/i, '')
      .trim();

    // Year-only copyright notice is not a valid holder, unless followed by "All rights reserved."
    if (!rest) {
      return { ok: /all rights reserved\.?$/i.test(trimmed), owner: null };
    }

    // Strip trailing punctuation and re-check if "All rights reserved." preceded/followed comma
    const ownerCandidate = rest.replace(/[.,]+$/, '').trim();
    if (isStrictEntityName(ownerCandidate)) {
      return { ok: true, owner: ownerCandidate };
    }
    return { ok: false, owner: null };
  }
  return { ok: false, owner: null };
}

function isStrictCopyrightContinuation(prevTrimmed, trimmed) {
  if (!/^(?:portions\s+)?(?:copyright|\(c\)|©)\b/i.test(prevTrimmed)) {
    return false;
  }
  if (/all rights reserved\.?$/i.test(prevTrimmed)) {
    return false;
  }
  // Only allow a continuation if the previous line ended with a year/comma (no owner yet)
  const afterYear = prevTrimmed
    .replace(/^(?:portions\s+)?(?:copyright|\(c\)|©)\s*(?:\(c\)|©)?\s*/i, '')
    .replace(/^(?:<year>|\d{4}(?:\s*[-–,]\s*(?:\d{4}|present))*)\s*,?\s*/i, '')
    .trim();
  if (afterYear) {
    return false;
  }
  return isStrictEntityName(trimmed);
}

/**
 * Checks whether a captured holder matches a closed-set standard allowlist
 * OR (when allowedOwners is provided) strictly equals one of the validated
 * copyright owners declared at the top of the same LICENSE block.
 */
function isAllowedHolder(rawHolder, standardSet, allowedOwners = null) {
  const norm = normalizeForMatch(rawHolder).replace(/[.,]+$/, '').trim();
  const normWithDot = normalizeForMatch(rawHolder).trim();
  if (standardSet.has(norm) || standardSet.has(normWithDot)) {
    return true;
  }
  if (allowedOwners && allowedOwners.size > 0) {
    if (allowedOwners.has(norm)) {
      return true;
    }
  }
  return false;
}

// Anchored exact SPDX templates (^...$ over entire normalized block).
const HOLDER_SLOT = '([a-z0-9 ,&\'()/\\-+@<>._\\[\\]]{1,120}?)';

const MIT_RE = new RegExp(
  `^permission is hereby granted, free of charge, to any person obtaining a copy of (?:this software and associated documentation files|this source file) \\(the "(?:software|materials)"\\), to deal in the (?:software|materials) without restriction, including without limitation(?: on)? the rights to use, copy, modify, merge, publish, distribute, sublicense, and\\/or sell copies of the (?:software|materials),? and to permit persons to whom the (?:software|materials) is furnished to do so, subject to the following conditions: the above copyright notice and this permission notice(?: \\(including the next paragraph\\))? shall be included in all copies or substantial portions of the (?:software|materials)\\. the (?:software is|materials are) provided "as is", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose and non[- ]?infringement\\. in no event shall (?<h1>${HOLDER_SLOT}) be liable for any claim, damages or other liability, whether in an action of contract, tort or otherwise, arising from, out of or in connection with the (?:software|materials) or the use or other dealings in the (?:software|materials)\\.$`,
);

const BSD_2_CLAUSE_RE = new RegExp(
  `^redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met: (?:1\\.|\\*|-) ?redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer\\. (?:2\\.|\\*|-) ?redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and\\/or other materials provided with the distribution\\. this(?: software)? is provided by (?<h1>${HOLDER_SLOT}) "as is" and any express(?:ed)? or implied warranties, including, but not limited to, the implied warranties of merchantability and fitness for a particular purpose are disclaimed\\. in no event shall (?<h2>${HOLDER_SLOT}) be liable for any direct, indirect, incidental, special, exemplary, or consequential damages \\(including, but not limited to, procurement of substitute goods or services; loss of use, data, or profits; or business interruption\\) however caused and on any theory of liability, whether in contract, strict liability, or tort \\(including negligence or otherwise\\) arising in any way out of the use of this(?: software)?, even if advised of the possibility of such damage\\.$`,
);

const BSD_3_CLAUSE_RE = new RegExp(
  `^redistribution and use in source and binary forms(?: of the theme)?, with or without modification, (?:are|is) permitted provided that the following conditions are met: (?:1\\.|\\*|-) ?redistributions of (?:source code|works) must retain the (?:above|original) copyright notice, this list of conditions and the following disclaimer\\. (?:2\\.|\\*|-) ?redistributions in binary form must reproduce the (?:above|original) copyright notice, this list of conditions and the following disclaimer in the documentation and\\/or other materials provided with the distribution\\. (?:3\\.|\\*|-) ?neither the name(?:s)? of (?<h1>${HOLDER_SLOT}) nor the names of (?:its|their) contributors may be used to endorse or promote products derived from this software without specific prior written permission\\. this(?: software)? is provided by (?<h2>${HOLDER_SLOT}) "as is" and any express(?:ed)? or implied warranties, including, but not limited to, the implied warranties of merchantability and fitness for a particular purpose are disclaimed\\. in no event shall (?<h3>${HOLDER_SLOT}) be liable for any direct, indirect, incidental, special, exemplary, or consequential damages \\(including, but not limited to, procurement of substitute goods or services; loss of use, data, or profits; or business interruption\\) however caused and on any theory of liability, whether in contract, strict liability, or tort \\(including negligence or otherwise\\) arising in any way out of the use of this(?: software)?, even if advised of the possibility of such damage\\.$`,
);

const ISC_RE =
  /^permission to use, copy, modify, and\/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies\. the software is provided "as is" and the author disclaims all warranties with regard to this software including all implied warranties of merchantability and fitness\. in no event shall the author be liable for any special, direct, indirect, or consequential damages or any damages whatsoever resulting from loss of use, data or profits, whether in an action of contract, negligence or other tortious action, arising out of or in connection with the use or performance of this software\.$/;

const ZLIB_RE =
  /^this software is provided 'as-is', without any express or implied warranty\. in no event will the authors be held liable for any damages arising from the use of this software\. permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the following restrictions: (?:1\.|\*|-) ?the origin of this software must not be misrepresented; you must not claim that you wrote the original software\. if you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required\. (?:2\.|\*|-) ?altered source versions must be plainly marked as such, and must not be misrepresented as being the original software\. (?:3\.|\*|-) ?this notice may not be removed or altered from any source distribution\.$/;

const BSL_1_0_RE =
  /^permission is hereby granted, free of charge, to any person or organization obtaining a copy of the software and accompanying documentation covered by this license \(the "software"\) to use, reproduce, display, distribute, execute, and transmit the software, and to prepare derivative works of the software, and to permit third-parties to whom the software is furnished to do so, all subject to the following: the copyright notices in the software and this entire statement, including the above license grant, this restriction and the following disclaimer, must be included in all copies of the software, in whole or in part, and all derivative works of the software, unless such copies or derivative works are solely in the form of machine-executable object code generated by a source language processor\. the software is provided "as is", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose, title and non-infringement\. in no event shall the copyright holders or anyone distributing the software be liable for any damages or other liability, whether in contract, tort or otherwise, arising from, out of or in connection with the software or the use or other dealings in the software\.$/;

const UNLICENSE_RE =
  /^this is free and unencumbered software released into the public domain\. anyone is free to copy, modify, publish, use, compile, sell, or distribute this software, either in source code form or as a compiled binary, for any purpose, commercial or non-commercial, and by any means\. in jurisdictions that recognize copyright laws, the author or authors of this software dedicate any and all copyright interest in the software to the public domain\. we make this dedication for the benefit of the public at large and to the detriment of our heirs and successors\. we intend this dedication to be an overt act of relinquishment in perpetuity of all present and future rights to this software under copyright law\. the software is provided "as is", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose and noninfringement\. in no event shall the authors be liable for any claim, damages or other liability, whether in an action of contract, tort or otherwise, arising from, out of or in connection with the software or the use or other dealings in the software\.(?: for more information, please refer to <http:\/\/unlicense\.org\/?>)?$/;

const UNICODE_3_0_RE =
  /^(?:notice to user: carefully read the following legal agreement\. by downloading, installing, copying or otherwise using data files, and\/or software, you unequivocally accept, and agree to be bound by, all of the terms and conditions of this agreement\. if you do not agree, do not download, install, copy, distribute or use the data files or software\. )?permission is hereby granted, free of charge, to any person obtaining a copy of data files and any associated documentation \(the "data files"\) or software and any associated documentation \(the "software"\) to deal in the data files or software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, and\/or sell copies of the data files or software, and to permit persons to whom the data files or software are furnished to do so, provided that either \(a\) this copyright and permission notice appear with all copies of the data files or software, or \(b\) this copyright and permission notice appear in associated documentation\. the data files and software are provided "as is", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose and noninfringement of third party rights\. in no event shall the copyright holder or holders included in this notice be liable for any claim, or any special indirect or consequential damages, or any damages whatsoever resulting from loss of use, data or profits, whether in an action of contract, negligence or other tortious action, arising out of or in connection with the use or performance of the data files or software\. except as contained in this notice, the name of a copyright holder shall not be used in advertising or otherwise to promote the sale, use or other dealings in these data files or software without prior written authorization of the copyright holder\.$/;

const APACHE_APPENDIX_RE = new RegExp(
  `^appendix: how to apply the apache license to your work\\. to apply the apache license to your work, attach the following boilerplate notice, with the fields enclosed by brackets "\\[\\]" replaced with your own identifying information\\. \\(don't include the brackets!\\) the text should be enclosed in the appropriate comment syntax for the file format\\. we also recommend that a file or class name and description of purpose be included on the same "printed page" as the copyright notice for easier identification within third-party archives\\. copyright (?<h1>${HOLDER_SLOT}) licensed under the apache license, version 2\\.0 \\(the "license"\\); you may not use this file except in compliance with the license\\. you may obtain a copy of the license at http:\\/\\/www\\.apache\\.org\\/licenses\\/license-2\\.0 unless required by applicable law or agreed to in writing, software distributed under the license is distributed on an "as is" basis, without warranties or conditions of any kind, either express or implied\\. see the license for the specific language governing permissions and limitations under the license\\.$`,
);

const APACHE_SHORT_REF_RE =
  /^licensed under the apache license, version 2\.0 \(the "license"\); you may not use this file except in compliance with the license\. you may obtain a copy of the license at http:\/\/www\.apache\.org\/licenses\/license-2\.0 unless required by applicable law or agreed to in writing, software distributed under the license is distributed on an "as is" basis, without warranties or conditions of any kind, either express or implied\. see the license for the specific language governing permissions and limitations under the license\.$/;

// Exact whole-line heading patterns (^...$ — NEVER prefix-only!).
const HEADING_PATTERNS = {
  MIT: /^(?:the )?mit license(?: \(mit\))?$/,
  'BSD-2-Clause':
    /^(?:the )?(?:bsd[ -]2-clause(?: "simplified")?(?: license)?|simplified bsd license)$/,
  'BSD-3-Clause':
    /^(?:the )?(?:bsd[ -]3-clause(?: "new" or "revised")?(?: license)?|new bsd license|revised bsd license)$/,
  ISC: /^isc license(?: \(isc\))?$/,
  Zlib: /^(?:the )?zlib(?:\/libpng)? license$/,
  'BSL-1.0': /^boost software license\s*-\s*version 1\.0(?:\s*-\s*august 17th, 2003)?$/,
  Unlicense: /^(?:the )?unlicense$/,
  'Unicode-3.0':
    /^(?:unicode license v3(?: copyright and permission notice)?|unicode, inc\. license agreement - data files and software)$/,
};

// Positive closed-set allowlist for reviewed multi-section LICENSE package headers.
const REVIEWED_SECTION_LABELS = new Set([
  // Verified multi-section LICENSE in url_launcher_web 2.4.1 (BSD-3-Clause + Apache-2.0).
  'url_launcher_web',
  'platform_detect',
]);

/**
 * Strips ONLY an exact whole-line standard heading and strictly validated
 * leading copyright notice lines. Returns { body, owners }.
 */
function stripExactHeadingAndCopyright(rawBlock, exactHeadingRe) {
  const lines = rawBlock.replace(/\r\n/g, '\n').split('\n');
  const owners = new Set();
  let i = 0;
  let headingConsumed = false;
  let sectionLabelConsumed = false;

  while (i < lines.length) {
    const cleaned = lines[i].trim().replace(/^[#*\s]+|[#*\s]+$/g, '');
    if (!cleaned) {
      i += 1;
      continue;
    }
    if (!sectionLabelConsumed && REVIEWED_SECTION_LABELS.has(cleaned.toLowerCase())) {
      sectionLabelConsumed = true;
      i += 1;
      continue;
    }
    if (!headingConsumed && exactHeadingRe) {
      // Prefer two-non-empty-line exact heading match (e.g. "UNICODE LICENSE V3\n\nCOPYRIGHT AND PERMISSION NOTICE")
      let nextIdx = i + 1;
      while (nextIdx < lines.length && !lines[nextIdx].trim()) {
        nextIdx += 1;
      }
      if (nextIdx < lines.length) {
        const nextCleaned = lines[nextIdx].trim().replace(/^[#*\s]+|[#*\s]+$/g, '');
        if (nextCleaned && exactHeadingRe.test(normalizeForMatch(`${cleaned} ${nextCleaned}`))) {
          headingConsumed = true;
          i = nextIdx + 1;
          continue;
        }
      }
      if (exactHeadingRe.test(normalizeForMatch(cleaned))) {
        headingConsumed = true;
        i += 1;
        continue;
      }
    }

    const parsed = parseStrictCopyrightLine(cleaned);
    if (parsed.ok) {
      if (parsed.owner) {
        owners.add(normalizeOwnerForBinding(parsed.owner));
      }
      i += 1;
      while (i < lines.length) {
        const nextCleaned = lines[i].trim().replace(/^[#*\s]+|[#*\s]+$/g, '');
        if (!nextCleaned) break;
        const nextParsed = parseStrictCopyrightLine(nextCleaned);
        if (nextParsed.ok) {
          if (nextParsed.owner) {
            owners.add(normalizeOwnerForBinding(nextParsed.owner));
          }
          i += 1;
          continue;
        }
        if (isStrictCopyrightContinuation(cleaned, nextCleaned)) {
          owners.add(normalizeOwnerForBinding(nextCleaned));
          i += 1;
          continue;
        }
        break;
      }
      continue;
    }
    break;
  }

  return {
    body: normalizeForMatch(lines.slice(i).join('\n')),
    owners,
  };
}

function isValidApacheAppendix(remainder) {
  const m = remainder.match(APACHE_APPENDIX_RE);
  if (!m || !m.groups) return false;
  const raw = m.groups.h1.trim();
  if (raw === '[yyyy] [name of copyright owner]') {
    return true;
  }
  return parseStrictCopyrightLine(`Copyright ${raw}`).ok;
}

/**
 * Matches a single normalized license block strictly against the SPDX allowlist.
 * Returns the exact SPDX identifier, or null if it does not strictly match.
 */
function matchExactSingleLicense(rawBlock) {
  // MIT: liability holder must come strictly from STANDARD_MIT_HOLDERS closed set
  {
    const { body } = stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS.MIT);
    const m = body.match(MIT_RE);
    if (m && m.groups && isAllowedHolder(m.groups.h1, STANDARD_MIT_HOLDERS)) {
      return 'MIT';
    }
  }

  // BSD-2-Clause: AS-IS and liability holders must come from closed set (or validated copyright owner)
  {
    const { body, owners } = stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS['BSD-2-Clause']);
    const m = body.match(BSD_2_CLAUSE_RE);
    if (
      m &&
      m.groups &&
      isAllowedHolder(m.groups.h1, STANDARD_BSD_LIABILITY_HOLDERS, owners) &&
      isAllowedHolder(m.groups.h2, STANDARD_BSD_LIABILITY_HOLDERS, owners)
    ) {
      return 'BSD-2-Clause';
    }
  }

  // BSD-3-Clause: endorsement / AS-IS / liability holders must come from closed set or validated owner
  {
    const { body, owners } = stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS['BSD-3-Clause']);
    const m = body.match(BSD_3_CLAUSE_RE);
    if (
      m &&
      m.groups &&
      isAllowedHolder(m.groups.h1, STANDARD_BSD_ENDORSEMENT_HOLDERS, owners) &&
      isAllowedHolder(m.groups.h2, STANDARD_BSD_LIABILITY_HOLDERS, owners) &&
      isAllowedHolder(m.groups.h3, STANDARD_BSD_LIABILITY_HOLDERS, owners)
    ) {
      return 'BSD-3-Clause';
    }
  }

  if (ISC_RE.test(stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS.ISC).body)) {
    return 'ISC';
  }
  if (ZLIB_RE.test(stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS.Zlib).body)) {
    return 'Zlib';
  }
  if (BSL_1_0_RE.test(stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS['BSL-1.0']).body)) {
    return 'BSL-1.0';
  }
  if (UNLICENSE_RE.test(stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS.Unlicense).body)) {
    return 'Unlicense';
  }
  if (
    UNICODE_3_0_RE.test(stripExactHeadingAndCopyright(rawBlock, HEADING_PATTERNS['Unicode-3.0']).body)
  ) {
    return 'Unicode-3.0';
  }

  // Apache-2.0 (exact full text with optional standard appendix, or exact short boilerplate)
  const { body: norm } = stripExactHeadingAndCopyright(rawBlock, null);
  if (norm) {
    const endMarker = 'end of terms and conditions';
    if (norm.startsWith(APACHE_2_0_BODY)) {
      const remainder = norm.slice(APACHE_2_0_BODY.length).trim();
      if (!remainder || isValidApacheAppendix(remainder)) {
        return 'Apache-2.0';
      }
      return null;
    }
    if (APACHE_SHORT_REF_RE.test(norm)) {
      return 'Apache-2.0';
    }
    const endIdx = norm.indexOf(endMarker);
    if (endIdx !== -1) {
      const head = norm.slice(0, endIdx + endMarker.length);
      const tail = norm.slice(endIdx + endMarker.length).trim();
      if (head === APACHE_2_0_BODY && (!tail || isValidApacheAppendix(tail))) {
        return 'Apache-2.0';
      }
    }
  }

  // CC0-1.0 Universal (exact full body)
  if (norm === CC0_1_0_BODY) {
    return 'CC0-1.0';
  }

  return null;
}

/**
 * Provides diagnostic labels for well-known rejected licenses (never used to allow).
 */
function diagnoseRejectedLicense(rawText) {
  const norm = normalizeForMatch(rawText);
  if (/all advertising materials mentioning features or use of this software must display/.test(norm)) {
    return 'BSD-4-Clause (advertising clause not allowed)';
  }
  if (/the software shall be used for good, not evil/.test(norm)) {
    return 'JSON License (field-of-use restriction not allowed)';
  }
  if (
    /^mit no attribution\b|\bmit-0\b/.test(norm) ||
    (/permission is hereby granted, free of charge/.test(norm) &&
      !/subject to the following conditions/.test(norm))
  ) {
    return 'MIT-0 (not in AGENTS.md allowlist)';
  }
  if (/gnu affero general public license/.test(norm)) {
    return 'AGPL (forbidden Copyleft)';
  }
  if (/gnu lesser general public license|gnu library general public license/.test(norm)) {
    return 'LGPL (forbidden Copyleft)';
  }
  if (/gnu general public license/.test(norm)) {
    return 'GPL (forbidden Copyleft)';
  }
  if (/server side public license/.test(norm)) {
    return 'SSPL (forbidden license)';
  }
  if (/business source license/.test(norm)) {
    return 'BUSL (forbidden license)';
  }
  if (/mozilla public license/.test(norm)) {
    return 'MPL-2.0 (restricted; requires explicit maintainer approval)';
  }
  return null;
}

function splitLicenseSections(rawText) {
  const normalized = rawText.replace(/\r\n/g, '\n');
  const byRule = normalized
    .split(/\n[ \t]*[=\-_]{3,}[ \t]*\n/)
    .map((s) => s.trim())
    .filter(Boolean);
  if (byRule.length > 1) {
    return byRule;
  }
  return [normalized.trim()];
}

function splitByCopyrightBoundary(rawText) {
  const sections = rawText
    .replace(/\r\n/g, '\n')
    .split(/\n[ \t]*\n(?=[ \t]*(?:portions )?copyright\b)/i)
    .map((s) => s.trim())
    .filter(Boolean);
  return sections.length > 1 ? sections : null;
}

function isExplicitDualOrHeader(rawText) {
  const norm = normalizeForMatch(rawText);
  return (
    /\bdual[- ]licensed under\b/.test(norm) ||
    /\blicensed under either\b/.test(norm) ||
    /\byou may (?:choose|elect) to (?:license|use) (?:this|the) (?:software|code|library) under\b/.test(
      norm,
    )
  );
}

/**
 * Evaluates an explicit dual-license OR preamble only when the file ALSO
 * contains the full strict text of an allowlisted license option.
 */
function tryStrictDualOr(rawText) {
  if (!isExplicitDualOrHeader(rawText)) {
    return null;
  }

  const lines = rawText.replace(/\r\n/g, '\n').split('\n');
  const bodyStartIdx = lines.findIndex((line) =>
    /^(?:copyright\b|mit license|apache license|redistribution and use|permission is hereby granted|boost software license)/i.test(
      line.trim(),
    ),
  );
  if (bodyStartIdx <= 0) {
    return null;
  }

  const preamble = lines.slice(0, bodyStartIdx).join('\n');
  if (!isExplicitDualOrHeader(preamble)) {
    return null;
  }

  const bodyText = lines.slice(bodyStartIdx).join('\n');
  const sections = splitLicenseSections(bodyText);
  const matched = [];
  for (const sec of sections) {
    const id = matchExactSingleLicense(sec);
    if (id && ALLOWED_LICENSES.has(id)) {
      matched.push(id);
    }
  }

  return matched.length > 0 ? matched : null;
}

/**
 * Classifies an entire LICENSE file content strictly.
 * Returns { ok: boolean, licenses: string[], reason: string }.
 */
export function classifyLicenseFile(rawText, fileLabel = 'LICENSE') {
  const trimmed = rawText.trim();
  if (!trimmed) {
    return { ok: false, licenses: [], reason: `Empty license file: ${fileLabel}` };
  }

  // 1. Direct strict single-license match
  const direct = matchExactSingleLicense(trimmed);
  if (direct) {
    return { ok: true, licenses: [direct], reason: fileLabel };
  }

  // 2. Explicit dual-license OR preamble + strict allowlisted body
  const dualOr = tryStrictDualOr(trimmed);
  if (dualOr && dualOr.length > 0) {
    return {
      ok: true,
      licenses: [...new Set(dualOr)],
      reason: `${fileLabel} (dual-licensed OR; selecting ${dualOr[0]})`,
    };
  }

  // 3. Multi-section file: default AND semantics — every section must strictly pass
  const sections = splitLicenseSections(trimmed);
  if (sections.length > 1) {
    const matched = [];
    for (let idx = 0; idx < sections.length; idx += 1) {
      const sec = sections[idx];
      const secId = matchExactSingleLicense(sec);
      if (!secId) {
        const diag = diagnoseRejectedLicense(sec);
        return {
          ok: false,
          licenses: [],
          reason: diag
            ? `${fileLabel} section ${idx + 1}: ${diag}`
            : `${fileLabel} section ${idx + 1} does not strictly match any allowlisted SPDX template`,
        };
      }
      matched.push(secId);
    }
    return { ok: true, licenses: [...new Set(matched)], reason: fileLabel };
  }

  // 3b. Concatenated multi-license file separated by blank line + new Copyright line (strict AND)
  const copyrightSections = splitByCopyrightBoundary(trimmed);
  if (copyrightSections) {
    const matched = [];
    for (let idx = 0; idx < copyrightSections.length; idx += 1) {
      const sec = copyrightSections[idx];
      const secId = matchExactSingleLicense(sec);
      if (!secId) {
        const diag = diagnoseRejectedLicense(sec);
        return {
          ok: false,
          licenses: [],
          reason: diag
            ? `${fileLabel} block ${idx + 1}: ${diag}`
            : `${fileLabel} block ${idx + 1} does not strictly match any allowlisted SPDX template`,
        };
      }
      matched.push(secId);
    }
    return { ok: true, licenses: [...new Set(matched)], reason: fileLabel };
  }

  // 4. Reject anything else
  const diag = diagnoseRejectedLicense(trimmed);
  return {
    ok: false,
    licenses: [],
    reason: diag
      ? `Rejected license in ${fileLabel}: ${diag}`
      : `License text in ${fileLabel} does not strictly match any allowlisted SPDX template`,
  };
}

function expandHome(inputPath) {
  if (!inputPath) return inputPath;
  if (inputPath === '~') return os.homedir();
  if (inputPath.startsWith('~/') || inputPath.startsWith('~\\')) {
    return path.join(os.homedir(), inputPath.slice(2));
  }
  return inputPath;
}

function parseArgs(argv) {
  const args = {
    pubspecLock: 'app/pubspec.lock',
    pubCache: process.env.PUB_CACHE || path.join(os.homedir(), '.pub-cache'),
  };

  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === '--pubspec-lock') {
      const value = argv[++i];
      if (!value) throw new Error('Missing value for --pubspec-lock');
      args.pubspecLock = value;
    } else if (token.startsWith('--pubspec-lock=')) {
      args.pubspecLock = token.slice('--pubspec-lock='.length);
    } else if (token === '--pub-cache') {
      const value = argv[++i];
      if (!value) throw new Error('Missing value for --pub-cache');
      args.pubCache = value;
    } else if (token.startsWith('--pub-cache=')) {
      args.pubCache = token.slice('--pub-cache='.length);
    } else if (token === '--help' || token === '-h') {
      console.log(
        'Usage: node scripts/audit_dart_licenses.mjs --pubspec-lock <path> --pub-cache <path>',
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${token}`);
    }
  }

  return {
    pubspecLock: path.resolve(expandHome(args.pubspecLock)),
    pubCache: path.resolve(expandHome(args.pubCache)),
  };
}

function unquoteYaml(raw) {
  const value = raw.trim();
  if (
    value.length >= 2 &&
    ((value.startsWith('"') && value.endsWith('"')) ||
      (value.startsWith("'") && value.endsWith("'")))
  ) {
    return value.slice(1, -1);
  }
  return value;
}

function parsePubspecLock(content) {
  const lines = content.split(/\r?\n/);
  const packages = [];
  let inPackages = false;
  let current = null;
  let inDescription = false;

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) {
      continue;
    }

    const indent = line.length - line.trimStart().length;

    if (indent === 0) {
      if (trimmed === 'packages:') {
        inPackages = true;
        current = null;
        inDescription = false;
      } else {
        inPackages = false;
        current = null;
        inDescription = false;
      }
      continue;
    }

    if (!inPackages) continue;

    if (indent === 2 && trimmed.endsWith(':')) {
      const name = unquoteYaml(trimmed.slice(0, -1));
      current = {
        name,
        dependency: '',
        source: '',
        version: '',
        description: {},
      };
      packages.push(current);
      inDescription = false;
      continue;
    }

    if (!current) continue;

    if (indent === 4) {
      inDescription = false;
      const sepIdx = trimmed.indexOf(':');
      if (sepIdx === -1) continue;
      const key = trimmed.slice(0, sepIdx).trim();
      const rawVal = trimmed.slice(sepIdx + 1).trim();
      if (key === 'description') {
        if (rawVal) {
          current.description = unquoteYaml(rawVal);
        } else {
          current.description = {};
          inDescription = true;
        }
      } else if (key === 'dependency' || key === 'source' || key === 'version') {
        current[key] = unquoteYaml(rawVal);
      }
      continue;
    }

    if (indent >= 6 && inDescription && typeof current.description === 'object') {
      const sepIdx = trimmed.indexOf(':');
      if (sepIdx === -1) continue;
      const key = trimmed.slice(0, sepIdx).trim();
      const rawVal = trimmed.slice(sepIdx + 1).trim();
      current.description[key] = unquoteYaml(rawVal);
    }
  }

  return packages;
}

function hostDirCandidates(rawUrl) {
  const urlStr = rawUrl || 'https://pub.dev';
  const candidates = new Set();
  try {
    const parsed = new URL(urlStr);
    candidates.add(parsed.host);
    candidates.add(parsed.hostname);
    candidates.add(urlStr.replace(/^https?:\/\//, '').replace(/[/:]/g, '%'));
  } catch {
    candidates.add('pub.dev');
  }
  return [...candidates];
}

function resolvePackageDir(pkg, pubCache, lockDir) {
  if (pkg.source === 'path') {
    const relPath =
      typeof pkg.description === 'object' ? pkg.description.path : String(pkg.description || '');
    if (!relPath) return null;
    const candidate = path.resolve(lockDir, relPath);
    return fs.existsSync(candidate) ? candidate : null;
  }

  if (pkg.source === 'hosted') {
    const hostedRoot = path.join(pubCache, 'hosted');
    if (!fs.existsSync(hostedRoot)) return null;

    const dirName = `${pkg.name}-${pkg.version}`;
    const rawUrl = typeof pkg.description === 'object' ? pkg.description.url : '';
    for (const host of hostDirCandidates(rawUrl)) {
      const candidate = path.join(hostedRoot, host, dirName);
      if (fs.existsSync(candidate)) return candidate;
    }

    for (const entry of fs.readdirSync(hostedRoot, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const candidate = path.join(hostedRoot, entry.name, dirName);
      if (fs.existsSync(candidate)) return candidate;
    }
    return null;
  }

  if (pkg.source === 'git') {
    const gitRoot = path.join(pubCache, 'git');
    if (!fs.existsSync(gitRoot)) return null;
    const resolvedRef =
      typeof pkg.description === 'object' ? pkg.description['resolved-ref'] || '' : '';
    if (resolvedRef) {
      const exact = path.join(gitRoot, `${pkg.name}-${resolvedRef}`);
      if (fs.existsSync(exact)) return exact;
      const prefix = `${pkg.name}-${resolvedRef.slice(0, 7)}`;
      for (const entry of fs.readdirSync(gitRoot, { withFileTypes: true })) {
        if (entry.isDirectory() && entry.name.startsWith(prefix)) {
          return path.join(gitRoot, entry.name);
        }
      }
    }
    return null;
  }

  return null;
}

function findLicenseFiles(pkgDir) {
  const exactNames = new Set([
    'license',
    'license.md',
    'license.txt',
    'licence',
    'licence.md',
    'licence.txt',
    'copying',
    'copying.md',
    'copying.txt',
  ]);

  const files = [];
  for (const entry of fs.readdirSync(pkgDir, { withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const lower = entry.name.toLowerCase();
    if (exactNames.has(lower) || lower.startsWith('license.') || lower.startsWith('licence.')) {
      files.push(path.join(pkgDir, entry.name));
    }
  }
  return files.sort();
}

function auditPackage(pkg, pubCache, lockDir) {
  if (pkg.source === 'sdk') {
    if (KNOWN_FLUTTER_SDK_PACKAGES.has(pkg.name)) {
      return {
        name: pkg.name,
        version: pkg.version,
        source: pkg.source,
        status: 'PASS',
        licenses: ['BSD-3-Clause (SDK)'],
        reason: 'Flutter/Dart SDK package',
      };
    }
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `Unrecognized SDK package: ${pkg.name}`,
    };
  }

  const pkgDir = resolvePackageDir(pkg, pubCache, lockDir);
  if (!pkgDir) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `Package directory not found in cache (${pubCache})`,
    };
  }

  const licenseFiles = findLicenseFiles(pkgDir);
  if (licenseFiles.length === 0) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `No LICENSE file found in ${pkgDir}`,
    };
  }

  const combinedLicenses = new Set();
  const reasons = [];
  for (const file of licenseFiles) {
    const content = fs.readFileSync(file, 'utf8');
    const result = classifyLicenseFile(content, path.basename(file));
    if (!result.ok) {
      return {
        name: pkg.name,
        version: pkg.version,
        source: pkg.source,
        status: 'FAIL',
        licenses: [],
        reason: result.reason,
      };
    }
    for (const lic of result.licenses) combinedLicenses.add(lic);
    reasons.push(result.reason);
  }

  return {
    name: pkg.name,
    version: pkg.version,
    source: pkg.source,
    status: 'PASS',
    licenses: [...combinedLicenses],
    reason: reasons.join(', '),
  };
}

export function main(argv = process.argv.slice(2)) {
  const { pubspecLock, pubCache } = parseArgs(argv);

  if (!fs.existsSync(pubspecLock)) {
    console.error(`ERROR: pubspec.lock not found: ${pubspecLock}`);
    process.exit(1);
  }

  const content = fs.readFileSync(pubspecLock, 'utf8');
  if (!/^packages:/m.test(content)) {
    console.error(`ERROR: Invalid pubspec.lock (missing top-level "packages:"): ${pubspecLock}`);
    process.exit(1);
  }

  const packages = parsePubspecLock(content);
  const lockDir = path.dirname(pubspecLock);

  const results = packages.map((pkg) => auditPackage(pkg, pubCache, lockDir));
  const failures = results.filter((r) => r.status === 'FAIL');

  console.log(`Audited ${results.length} Dart/Flutter packages from ${pubspecLock}`);
  console.log(`Pub cache: ${pubCache}`);
  console.log('');

  for (const r of results) {
    const licLabel = r.licenses.length > 0 ? r.licenses.join(' + ') : 'UNKNOWN';
    console.log(`[${r.status}] ${r.name} ${r.version} (${r.source}) — ${licLabel} | ${r.reason}`);
  }

  console.log('');
  console.log(`Summary: ${results.length - failures.length} passed, ${failures.length} failed.`);

  if (failures.length > 0) {
    console.error('License audit FAILED. Disallowed or unrecognized packages:');
    for (const f of failures) {
      console.error(`  - ${f.name} ${f.version}: ${f.reason}`);
    }
    process.exit(1);
  }
}

const isCli =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isCli) {
  main();
}
