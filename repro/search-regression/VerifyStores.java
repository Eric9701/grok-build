package demo;

import java.util.Arrays;
import java.util.Collections;
import java.util.concurrent.atomic.AtomicInteger;

// 在样本目录之外编译运行，避免测试代码干扰搜索。
public final class VerifyStores {
    public static void main(String[] args) {
        AtomicInteger reads = new AtomicInteger();
        OpenApiOmsController api = new OpenApiOmsController(new StoreQueryService(brand -> {
            reads.incrementAndGet();
            return Arrays.asList(new SystemSphStoreInfoEntity(brand, "A"),
                    new SystemSphStoreInfoEntity(brand, "B"));
        }));
        assert api.querySphStoreInfo(new SphStoreInfoRequest("X", Collections.singleton("B")))
                .get(0).storeCode.equals("B");
        assert api.querySphStoreInfo(new SphStoreInfoRequest("X", null)).size() == 2;
        assert api.querySphStoreInfo(new SphStoreInfoRequest("X", Collections.emptySet())).size() == 2;
        assert reads.get() == 1;
        assert api.querySphStoreInfo(new SphStoreInfoRequest("Y", null)).get(0).brandCode.equals("Y");
        assert reads.get() == 2;
        try {
            new SphStoreInfoRequest(" ", null);
            throw new AssertionError("missing brand accepted");
        } catch (IllegalArgumentException expected) {
            System.out.println("Store filtering and cache checks passed");
        }
    }
}
