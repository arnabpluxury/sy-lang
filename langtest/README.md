# langtest

## Dev
Run:

  sy dev .

Then open:

  http://localhost:3000/
  http://localhost:3000/about
  http://localhost:3000/api/hello

## Files
- sy.config.sy: app config (v1 style: app: block; semicolons required)
- src/pages/*.syx: pages (SyX indentation UI; route derived from path; index.syx => /)
- src/api/*.syt: APIs (SyT; route METHOD "/path":)

