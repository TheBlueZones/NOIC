subprojects {
    repositories {
        mavenLocal()
        mavenCentral()
    }
    tasks.withType<Test>().configureEach { useJUnitPlatform() }
}
