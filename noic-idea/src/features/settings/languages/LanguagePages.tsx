/**
 * Settings › Languages & Frameworks › Go / Java / Node.js / PHP / Rust / TypeScript and
 * Build Tools › Maven: the toolchain each language's server and run configurations
 * use (applied by `ide-sdk` when language servers start and when run configurations load).
 */
import { useProject } from "@/platform/project";
import { useId } from "react";
import { Input, type SelectOption, T } from "@/ui";
import { JAVA_LANGUAGE_LEVELS } from "@/platform/languageSettings";
import { FormGroup, Row, Section, Select, Toggle, type RowProps } from "../components/Form";
import { usePageContext, useSetting } from "../components/context";
import { SdkField, useJdtlsJdk } from "./components";
import { isMavenThreadCount } from "./mavenThreads";
import { MavenSettingsFields } from "./MavenSettingsFields";
import { PathField, PathInput } from "./PathInput";
import styles from "./Sdk.module.css";

function FieldRow({ children, ...row }: RowProps) {
  return (
    <Row {...row}>
      <span className={styles.alignedField}>{children}</span>
    </Row>
  );
}

function SdkRow({
  k,
  label,
  hint,
  ...field
}: { k: string; label: string; hint?: string } & Omit<Parameters<typeof SdkField>[0], "value" | "onChange">) {
  const [value, set] = useSetting<string>(k);
  return (
    <Row label={label} hint={hint}>
      <SdkField {...field} value={value} onChange={set} />
    </Row>
  );
}

// ---------------------------------------------------------------------------
// Java

export const JAVA_LEVEL_OPTIONS: SelectOption[] = JAVA_LANGUAGE_LEVELS.map((level) =>
  level ? { value: level, label: level } : { value: "", label: "SDK default", detail: "from build / JDK" },
);

export function JavaPage() {
  const [shared, setShared] = useSetting<boolean>("languages.java.jdtlsShared");
  const { scope } = usePageContext();
  const workspace = useProject((s) => !!s.project?.workspace);
  const sharedDisabled = scope === "project" && workspace;
  const [vmArgs, setVmArgs] = useSetting<string>("languages.java.jdtlsVmArgs");
  const [languageLevel, setLanguageLevel] = useSetting<string>("languages.java.languageLevel");
  const [jdtlsJdk] = useSetting<string>("languages.java.jdtlsJdk");
  const jdtls = useJdtlsJdk(
    "Runs jdtls only; the project keeps its Project JDK. When empty, a suitable installed JDK is used first, otherwise Eclipse Temurin is downloaded automatically into a separate language-server folder. The jdtls executable itself is set in Language Servers.",
    jdtlsJdk ?? "",
  );
  const id = useId();
  return (
    <FormGroup className={styles.toolchainSettings}>
      <Section title="Project JDK" stackFields>
        <SdkRow
          k="languages.java.jdk"
          label="SDK"
          kind="jdk"
          emptyLabel="Auto"
          emptyDetail="per module, the JDK of its Java version"
          directory
          browseTitle="Select JDK Home Directory"
          aria-label="Project JDK"
          hint="Compiles and runs the project: Run/Debug and JAVA_HOME for Maven and Gradle; it also runs jdtls when new enough for it."
        />
        <FieldRow
          label="Language level"
          hint="Java source and bytecode compliance level when no build descriptor overrides it."
        >
          <Select
            value={languageLevel}
            options={JAVA_LEVEL_OPTIONS}
            onChange={setLanguageLevel}
            aria-label="Java language level"
          />
        </FieldRow>
      </Section>
      <Section title="Language Server" stackFields>
        <Toggle
          label="Share JDT LS across builds"
          checked={shared}
          onChange={setShared}
          disabled={sharedDisabled}
          hint={
            sharedDisabled
              ? "Shared JDT LS is available only in local ordinary project windows. Open a workspace member as a project to change this setting for it."
              : "Uses one JDT LS process for linked builds in each local ordinary project window. Other project windows use separate processes."
          }
        />
        <SdkRow
          k="languages.java.jdtlsJdk"
          label="JDK"
          kind="jdk"
          emptyLabel="Auto"
          emptyDetail="auto-managed; uses an installed JDK or downloads a runtime when needed"
          directory
          browseTitle="Select JDK Home Directory"
          aria-label="Language server JDK"
          hint={jdtls.hint}
          minJava={jdtls.minJava}
        />
        <FieldRow
          label="JVM options"
          htmlFor={id}
          hint="Passed to the JVM running jdtls (java.jdt.ls.vmargs), e.g. -Xmx4g. jdtls runs with -XX:+UseG1GC -XX:G1PeriodicGCInterval=60000 -XX:MinHeapFreeRatio=10 -XX:MaxHeapFreeRatio=30 -Xmx2G -Xms100m by default; an option set here replaces the default for the same setting, and another collector (e.g. -XX:+UseZGC) replaces the default collector options. A Lombok agent is added automatically: the one installed in Language Servers, else, when the project uses Lombok (its build, an inherited parent POM or Gradle build, or its sources' imports), the newest from the Maven / Gradle caches."
        >
          <Input
            id={id}
            mono
            className={styles.pathInput}
            value={vmArgs}
            placeholder="-Xmx4g"
            onChange={(e) => setVmArgs(e.target.value)}
          />
        </FieldRow>
      </Section>
    </FormGroup>
  );
}

// ---------------------------------------------------------------------------
// Build Tools › Gradle / Maven

export function GradlePage() {
  const [distribution, setDistribution] = useSetting<string>("languages.java.gradle.distribution");
  const [runUsing, setRunUsing] = useSetting<string>("languages.java.gradle.runUsing");
  const local = distribution === "local";
  return (
    <FormGroup className={styles.toolchainSettings}>
      <Section stackFields>
        <PathInput
          k="languages.java.gradle.userHome"
          label="Gradle user home"
          placeholder="~/.gradle"
          title="Select Gradle User Home Directory"
          hint="Sets GRADLE_USER_HOME. Empty uses Gradle's default."
        />
      </Section>
      <Section title="Build and Run" stackFields>
        <FieldRow
          label="Build and run using"
          hint="Gradle runs a main class as a JavaExec task on its source set's runtime classpath (Gradle's resource processing included). OpenIDEA launches it on the Java language server's classpath."
        >
          <Select
            value={runUsing || "gradle"}
            onChange={setRunUsing}
            aria-label="Build and run using"
            options={[
              { value: "gradle", label: "Gradle" },
              { value: "ide", label: "OpenIDEA" },
            ]}
          />
        </FieldRow>
      </Section>
      <Section title="Gradle runtime" stackFields>
        <Row
          label="Distribution"
          hint={
            local
              ? "Uses bin/gradle (bin/gradle.bat on Windows) instead of the wrapper or pinned toolchain."
              : "Uses the Gradle wrapper when present, otherwise the project-pinned mise/asdf Gradle, then Gradle on PATH."
          }
        >
          <div className={local ? styles.localDistribution : styles.alignedField}>
            <Select
              value={distribution}
              onChange={setDistribution}
              aria-label="Distribution"
              options={[
                { value: "wrapper", label: "Gradle wrapper" },
                { value: "local", label: "Local installation" },
              ]}
            />
            {local && (
              <PathField
                k="languages.java.gradle.home"
                aria-label="Gradle home"
                placeholder="Gradle installation directory"
                title="Select Gradle Home Directory"
              />
            )}
          </div>
        </Row>
        <SdkRow
          k="languages.java.gradle.jvm"
          label="Gradle JVM"
          kind="jdk"
          emptyLabel="Project JDK"
          directory
          browseTitle="Select JDK Home Directory"
          aria-label="Gradle JVM"
          hint="JDK used for Gradle sync, tasks, run configurations and tests. An explicit JAVA_HOME in a run configuration takes precedence."
        />
      </Section>
    </FormGroup>
  );
}

export function MavenPage() {
  const { scope } = usePageContext();
  const [autoDiscover, setAutoDiscover] = useSetting<boolean>("languages.java.maven.autoDiscover");
  const [delegateBuild, setDelegateBuild] = useSetting<boolean>("languages.java.maven.delegateBuild");
  const [runTestsUsing, setRunTestsUsing] = useSetting<string>("languages.java.maven.runTestsUsing");
  const [daemon, setDaemon] = useSetting<boolean>("languages.java.maven.daemon");
  const [downloadSources, setDownloadSources] = useSetting<boolean>("languages.java.maven.downloadSources");
  const [updateSnapshots, setUpdateSnapshots] = useSetting<boolean>("languages.java.maven.updateSnapshots");
  const [threads, setThreads] = useSetting<string>("languages.java.maven.threads");
  const threadsInvalid = !!threads?.trim() && !isMavenThreadCount(threads);
  const [activeProfiles, setActiveProfiles] = useSetting<string>("languages.java.maven.activeProfiles");
  const id = useId();
  return (
    <FormGroup className={styles.toolchainSettings}>
      <Section stackFields>
        <Toggle
          label="Always update snapshots"
          checked={updateSnapshots}
          onChange={setUpdateSnapshots}
          hint="Checks remote repositories for newer SNAPSHOT dependencies on every sync, build and run (-U)."
        />
        <Row
          label="Thread count"
          htmlFor={id}
          hint={
            threadsInvalid ? (
              <span className={styles.error} role="alert">
                <T>
                  Not a thread count Maven accepts, so builds run serially. Use a number (4) or a core multiplier (2C,
                  2.5C).
                </T>
              </span>
            ) : (
              "Passed as -T to Maven builds and run configurations: a thread count (4) or a core multiplier (2C, 2.5C) for parallel builds of multi-module projects. Empty runs Maven serially."
            )
          }
        >
          <Input
            id={id}
            mono
            invalid={threadsInvalid}
            className={styles.mavenThreads}
            value={threads}
            placeholder="4, 2C"
            onChange={(e) => setThreads(e.target.value.trim())}
            aria-label="Thread count"
          />
        </Row>
      </Section>
      <Section title="Environment" stackFields>
        <MavenSettingsFields />
        <PathInput
          k="languages.java.maven.toolchains"
          label="Toolchains file"
          placeholder="~/.m2/toolchains.xml"
          title="Select Maven toolchains.xml"
          file
          hint="Passed as -t; selects the JDKs Maven compiles with."
        />
      </Section>
      <Section title="Importing" stackFields>
        {scope === "project" && (
          <Toggle
            label="Discover Maven projects automatically"
            checked={autoDiscover}
            onChange={setAutoDiscover}
            hint="When off, Maven loads only projects you add and their modules."
          />
        )}
        <Toggle
          label="Automatically download sources"
          checked={downloadSources}
          onChange={setDownloadSources}
          hint="The Java language server downloads the sources of all dependencies when it imports the project. When off, a library class opens decompiled and its Download Sources banner fetches the sources of that library only."
        />
      </Section>
      <Section title="Runner" stackFields>
        <Toggle
          label="Delegate IDE build/run actions to Maven"
          checked={delegateBuild}
          onChange={setDelegateBuild}
          hint="Run and Debug build Maven modules with Maven (the project's javac) instead of the Java language server. Editor problems still come from the language server."
        />
        <FieldRow
          label="Run tests using"
          hint="OpenIDEA runs a JUnit 4 or JUnit 5 test from the gutter on the Java language server's test classpath, without starting Maven, with the POM's Surefire configuration (argLine, system properties, environment variables, working directory). Maven runs it through Surefire, with filtered test resources."
        >
          <Select
            value={runTestsUsing || "ide"}
            onChange={setRunTestsUsing}
            aria-label="Run tests using"
            options={[
              { value: "ide", label: "OpenIDEA" },
              { value: "maven", label: "Maven" },
            ]}
          />
        </FieldRow>
        <SdkRow
          k="languages.java.maven.runnerJre"
          label="JRE"
          kind="jdk"
          emptyLabel="Use Project JDK"
          directory
          browseTitle="Select JDK Home Directory"
          aria-label="JRE"
          hint="JDK used for Maven sync, builds, goals and tests. An explicit JAVA_HOME in a run configuration takes precedence."
        />
        <FieldRow
          label="Active profiles"
          htmlFor={`${id}-profiles`}
          hint="Comma-separated profiles (-P), combined with Maven tool window choices; !id excludes a profile. A run configuration’s own -P replaces these profiles."
        >
          <Input
            id={`${id}-profiles`}
            mono
            className={styles.pathInput}
            value={activeProfiles}
            placeholder="dev,integration"
            onChange={(e) => setActiveProfiles(e.target.value)}
            aria-label="Active profiles"
          />
        </FieldRow>
      </Section>
      <Section stackFields>
        <Toggle
          label="Use Maven Daemon (mvnd)"
          checked={daemon}
          onChange={setDaemon}
          hint="Builds, sync and Maven run configurations run through mvnd for speed. It embeds its own Maven (the home and mvnw are bypassed), needs Java 17+ and builds in parallel by default. Falls back to mvn when mvnd is missing or the JDK is too old."
        />
        <PathInput
          k="languages.java.maven.mvndHome"
          label="Maven Daemon home path"
          placeholder="MVND_HOME, else auto-detected"
          title="Select Maven Daemon Home Directory"
          hint="The mvnd home (or its executable). Empty = $MVND_HOME, else mvnd on PATH."
        />
      </Section>
    </FormGroup>
  );
}
