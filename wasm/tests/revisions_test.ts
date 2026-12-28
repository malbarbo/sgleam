import { assertEquals } from "jsr:@std/assert";

// deno.json cannot read Cargo.lock, so the revisions of the files of the page
// are written there by hand, and this test fails when the two drift apart.
for (const name of ["sinteract", "srepl"]) {
  Deno.test(`the files of ${name} are at the revision of Cargo.lock`, async () => {
    const read = (path: string) =>
      Deno.readTextFile(new URL(path, import.meta.url));
    const lock = await read("../../Cargo.lock");
    const config = await read("deno.json");
    const locked = lock.match(
      new RegExp(
        `name = "${name}"\\n[^\\[]*?source = "git\\+[^#]*#([0-9a-f]{40})"`,
      ),
    )?.[1];
    const imported = config.match(
      new RegExp(`malbarbo/${name}/([0-9a-f]{40})/`),
    )?.[1];
    assertEquals(typeof locked, "string");
    assertEquals(imported, locked);
  });
}
