import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { classifyLicenseFile } from './audit_dart_licenses.mjs';

const SCRIPT_PATH = path.resolve(path.dirname(fileURLToPath(import.meta.url)), 'audit_dart_licenses.mjs');

const MIT_TEXT = `MIT License

Copyright (c) 2025 DuskTavern Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const BSD_2_CLAUSE_TEXT = `Copyright (c) 2025, Example Owner
All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

const BSD_3_CLAUSE_TEXT = `Copyright (c) 2025, The Dart project authors.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of Google LLC nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

const ISC_TEXT = `ISC License

Copyright 2025 Example Owner

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.`;

const ZLIB_TEXT = `zlib License

This software is provided 'as-is', without any express or implied warranty.  In no event will the authors be held liable for any damages arising from the use of this software.

Permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required.

2. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.`;

const BSL_1_0_TEXT = `Boost Software License - Version 1.0 - August 17th, 2003

Permission is hereby granted, free of charge, to any person or organization obtaining a copy of the software and accompanying documentation covered by this license (the "Software") to use, reproduce, display, distribute, execute, and transmit the Software, and to prepare derivative works of the Software, and to permit third-parties to whom the Software is furnished to do so, all subject to the following:

The copyright notices in the Software and this entire statement, including the above license grant, this restriction and the following disclaimer, must be included in all copies of the Software, in whole or in part, and all derivative works of the Software, unless such copies or derivative works are solely in the form of machine-executable object code generated by a source language processor.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE, TITLE AND NON-INFRINGEMENT. IN NO EVENT SHALL THE COPYRIGHT HOLDERS OR ANYONE DISTRIBUTING THE SOFTWARE BE LIABLE FOR ANY DAMAGES OR OTHER LIABILITY, WHETHER IN CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const UNLICENSE_TEXT = `This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or distribute this software, either in source code form or as a compiled binary, for any purpose, commercial or non-commercial, and by any means.

In jurisdictions that recognize copyright laws, the author or authors of this software dedicate any and all copyright interest in the software to the public domain. We make this dedication for the benefit of the public at large and to the detriment of our heirs and successors. We intend this dedication to be an overt act of relinquishment in perpetuity of all present and future rights to this software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <https://unlicense.org/>`;

const UNICODE_3_0_TEXT = `UNICODE LICENSE V3
COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a copy of data files and any associated documentation (the "Data Files") or software and any associated documentation (the "Software") to deal in the Data Files or Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, and/or sell copies of the Data Files or Software, and to permit persons to whom the Data Files or Software are furnished to do so, provided that either (a) this copyright and permission notice appear with all copies of the Data Files or Software, or (b) this copyright and permission notice appear in associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES, OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall not be used in advertising or otherwise to promote the sale, use or other dealings in these Data Files or Software without prior written authorization of the copyright holder.`;

// Regression fixtures reported in PR #3 review (MUST ALL FAIL!)
const BSD_4_CLAUSE_TEXT = `Copyright (c) 2025, Example Owner. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. All advertising materials mentioning features or use of this software must display the following acknowledgement:
This product includes software developed by the organization.

4. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY COPYRIGHT HOLDER "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL COPYRIGHT HOLDER BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

const MIT_0_TEXT = `MIT No Attribution

Copyright 2025 Example Owner

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const JSON_LICENSE_TEXT = `JSON License

Copyright (c) 2002 JSON.org

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

The Software shall be used for Good, not Evil.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const APACHE_SHORT_TEXT = `Copyright 2025 Google LLC

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    https://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.`;

test('allows exact SPDX allowlisted templates', () => {
  const cases = [
    ['MIT', MIT_TEXT],
    ['BSD-2-Clause', BSD_2_CLAUSE_TEXT],
    ['BSD-3-Clause', BSD_3_CLAUSE_TEXT],
    ['ISC', ISC_TEXT],
    ['Zlib', ZLIB_TEXT],
    ['BSL-1.0', BSL_1_0_TEXT],
    ['Unlicense', UNLICENSE_TEXT],
    ['Unicode-3.0', UNICODE_3_0_TEXT],
    ['Apache-2.0', APACHE_SHORT_TEXT],
  ];

  for (const [expected, text] of cases) {
    const res = classifyLicenseFile(text, 'LICENSE');
    assert.equal(res.ok, true, `Expected ${expected} to pass, got: ${res.reason}`);
    assert.deepEqual(res.licenses, [expected]);
  }
});

test('rejects BSD-4-Clause, MIT-0, and JSON (PR #3 review regressions)', () => {
  for (const [label, text] of [
    ['BSD-4-Clause', BSD_4_CLAUSE_TEXT],
    ['MIT-0', MIT_0_TEXT],
    ['JSON', JSON_LICENSE_TEXT],
  ]) {
    const res = classifyLicenseFile(text, 'LICENSE');
    assert.equal(res.ok, false, `Expected ${label} to be rejected!`);
  }
});

test('rejects allowlisted license with appended extra restriction', () => {
  const modifiedMit = `${MIT_TEXT}\n\nAdditional Restriction: Commercial use is strictly prohibited.`;
  assert.equal(classifyLicenseFile(modifiedMit).ok, false);

  const modifiedBsd = `${BSD_3_CLAUSE_TEXT}\n\nAdditional Term: You must pay royalties.`;
  assert.equal(classifyLicenseFile(modifiedBsd).ok, false);
});

test('rejects mutated MIT/BSD-3 holder, copyright, and heading injections (PR #3 re-review)', () => {
  const mutLiability = MIT_TEXT.replace(
    'IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE',
    'IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS; COMMERCIAL USE IS STRICTLY PROHIBITED; BE LIABLE',
  );
  assert.equal(classifyLicenseFile(mutLiability).ok, false, 'mut_liability must fail');

  const mutBsd3 = BSD_3_CLAUSE_TEXT.replace(
    'Neither the name of Google LLC nor the names of its contributors',
    'Neither the name of Google LLC; COMMERCIAL USE IS STRICTLY PROHIBITED; nor the names of its contributors',
  );
  assert.equal(classifyLicenseFile(mutBsd3).ok, false, 'mut_bsd3 must fail');

  const mutCopyright = MIT_TEXT.replace(
    'Copyright (c) 2025 DuskTavern Contributors',
    'Copyright (c) 2025 Example. Commercial use is strictly prohibited.',
  );
  assert.equal(classifyLicenseFile(mutCopyright).ok, false, 'mut_copyright must fail');

  const mutHeading = MIT_TEXT.replace(
    'MIT License',
    'MIT License - Commercial use is strictly prohibited',
  );
  assert.equal(classifyLicenseFile(mutHeading).ok, false, 'mut_heading must fail');
});

test('rejects plain natural-language restrictions without blacklisted keywords (PR #3 round-3)', () => {
  const plainRestrictionMit = MIT_TEXT.replace(
    'IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE',
    'IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS AND YOU MAY NOT USE THIS SOFTWARE FOR MILITARY PURPOSES BE LIABLE',
  );
  assert.equal(
    classifyLicenseFile(plainRestrictionMit).ok,
    false,
    'plain_restriction_mit must fail',
  );

  const plainRestrictionBsd3 = BSD_3_CLAUSE_TEXT.replace(
    'Neither the name of Google LLC nor the names of its contributors',
    'Neither the name of the copyright holder AND YOU MAY NOT SELL THIS SOFTWARE nor the names of its contributors',
  );
  assert.equal(
    classifyLicenseFile(plainRestrictionBsd3).ok,
    false,
    'plain_restriction_bsd3 must fail',
  );

  const plainCopyright = MIT_TEXT.replace(
    'Copyright (c) 2025 DuskTavern Contributors',
    'Copyright (c) 2025 Example you may not use this for military purposes',
  );
  assert.equal(classifyLicenseFile(plainCopyright).ok, false, 'plain_copyright must fail');
});

test('handles Dart BSD-3-Clause with no blank line after copyright notice', () => {
  const compactBsd3 = `Copyright 2017, the Dart project authors. All rights reserved.\n${BSD_3_CLAUSE_TEXT.split('\n\n').slice(1).join('\n\n')}`;
  const res = classifyLicenseFile(compactBsd3, 'LICENSE');
  assert.equal(res.ok, true, res.reason);
  assert.deepEqual(res.licenses, ['BSD-3-Clause']);
});

test('allows explicitly reviewed lowercase handle fzyzcjy in MIT LICENSE', () => {
  const frbMit = MIT_TEXT.replace(
    'Copyright (c) 2025 DuskTavern Contributors',
    'Copyright (c) 2021 fzyzcjy',
  );
  const res = classifyLicenseFile(frbMit, 'LICENSE');
  assert.equal(res.ok, true, res.reason);
  assert.deepEqual(res.licenses, ['MIT']);
});

test('allows SPDX-equivalent NON INFRINGEMENT and NON-INFRINGEMENT spellings in MIT LICENSE', () => {
  const spacedMit = MIT_TEXT.replace(
    'Copyright (c) 2025 DuskTavern Contributors',
    'Copyright (c) 2018 Miguel Ruivo',
  ).replace('NONINFRINGEMENT', 'NON INFRINGEMENT');
  const spacedRes = classifyLicenseFile(spacedMit, 'LICENSE');
  assert.equal(spacedRes.ok, true, spacedRes.reason);
  assert.deepEqual(spacedRes.licenses, ['MIT']);

  const hyphenMit = MIT_TEXT.replace('NONINFRINGEMENT', 'NON-INFRINGEMENT');
  const hyphenRes = classifyLicenseFile(hyphenMit, 'LICENSE');
  assert.equal(hyphenRes.ok, true, hyphenRes.reason);
  assert.deepEqual(hyphenRes.licenses, ['MIT']);
});

test('rejects forbidden, restricted, and unknown licenses', () => {
  assert.equal(classifyLicenseFile('GNU General Public License Version 3').ok, false);
  assert.equal(classifyLicenseFile('GNU Affero General Public License Version 3').ok, false);
  assert.equal(classifyLicenseFile('GNU Lesser General Public License Version 2.1').ok, false);
  assert.equal(classifyLicenseFile('Mozilla Public License Version 2.0').ok, false);
  assert.equal(classifyLicenseFile('Server Side Public License Version 1.0').ok, false);
  assert.equal(classifyLicenseFile('Business Source License 1.1').ok, false);
  assert.equal(classifyLicenseFile('Custom Proprietary License. All rights reserved.').ok, false);
  assert.equal(classifyLicenseFile('').ok, false);
});

test('enforces AND semantics for multi-section files and OR only with explicit dual-license preamble', () => {
  const andPass = `${MIT_TEXT}\n\n===\n\n${BSD_3_CLAUSE_TEXT}`;
  assert.deepEqual(classifyLicenseFile(andPass), {
    ok: true,
    licenses: ['MIT', 'BSD-3-Clause'],
    reason: 'LICENSE',
  });

  // Concatenated without rule separator (e.g. vector_math 2.1.4: BSD-3-Clause + Zlib)
  const concatPass = `${BSD_3_CLAUSE_TEXT}\n\nCopyright (C) 2013 Example Author\n\n${ZLIB_TEXT}`;
  assert.deepEqual(classifyLicenseFile(concatPass), {
    ok: true,
    licenses: ['BSD-3-Clause', 'Zlib'],
    reason: 'LICENSE',
  });

  const concatFail = `${BSD_3_CLAUSE_TEXT}\n\n${BSD_4_CLAUSE_TEXT}`;
  assert.equal(classifyLicenseFile(concatFail).ok, false);

  const andFail = `${MIT_TEXT}\n\n-----\n\n${BSD_4_CLAUSE_TEXT}`;
  assert.equal(classifyLicenseFile(andFail).ok, false);

  const fakeOr = `This package is dual-licensed under MIT or GPL-3.0.\n\n${JSON_LICENSE_TEXT}`;
  assert.equal(classifyLicenseFile(fakeOr).ok, false);

  const realDualOr = `This package is dual-licensed under MIT or GPL-3.0.\n\n${MIT_TEXT}\n\n-----\n\nGNU General Public License Version 3`;
  const res = classifyLicenseFile(realDualOr);
  assert.equal(res.ok, true, res.reason);
  assert.deepEqual(res.licenses, ['MIT']);
});

test('CLI exits 0 for allowlisted lockfile and 1 for BSD-4-Clause / MIT-0 / JSON / missing LICENSE', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-lic-cli-'));
  const cache = path.join(tmp, 'cache');

  function makePkg(name, version, text) {
    const dir = path.join(cache, 'hosted', 'pub.dev', `${name}-${version}`);
    fs.mkdirSync(dir, { recursive: true });
    if (text !== null) fs.writeFileSync(path.join(dir, 'LICENSE'), text, 'utf8');
  }

  function writeLock(entries) {
    const lockPath = path.join(tmp, 'pubspec.lock');
    const lines = ['packages:'];
    for (const [name, version, source = 'hosted'] of entries) {
      lines.push(`  ${name}:`);
      lines.push(`    dependency: "direct main"`);
      if (source === 'sdk') {
        lines.push(`    description: flutter`);
      } else {
        lines.push(`    description:`);
        lines.push(`      name: ${name}`);
        lines.push(`      url: "https://pub.dev"`);
      }
      lines.push(`    source: ${source}`);
      lines.push(`    version: "${version}"`);
    }
    fs.writeFileSync(lockPath, `${lines.join('\n')}\n`, 'utf8');
    return lockPath;
  }

  try {
    makePkg('ok_mit', '1.0.0', MIT_TEXT);
    makePkg('ok_bsd3', '1.0.0', BSD_3_CLAUSE_TEXT);
    const passLock = writeLock([
      ['flutter', '0.0.0', 'sdk'],
      ['ok_mit', '1.0.0'],
      ['ok_bsd3', '1.0.0'],
    ]);
    let r = spawnSync('node', [SCRIPT_PATH, '--pubspec-lock', passLock, '--pub-cache', cache], {
      encoding: 'utf8',
    });
    assert.equal(r.status, 0, r.stdout + r.stderr);

    for (const [name, text] of [
      ['bad_bsd4', BSD_4_CLAUSE_TEXT],
      ['bad_mit0', MIT_0_TEXT],
      ['bad_json', JSON_LICENSE_TEXT],
      ['bad_missing', null],
    ]) {
      makePkg(name, '1.0.0', text);
      const badLock = writeLock([[name, '1.0.0']]);
      r = spawnSync('node', [SCRIPT_PATH, '--pubspec-lock', badLock, '--pub-cache', cache], {
        encoding: 'utf8',
      });
      assert.equal(r.status, 1, `Expected CLI exit 1 for ${name}`);
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
